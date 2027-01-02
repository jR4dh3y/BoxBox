package service

import (
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"regexp"
	"strings"
	"sync"
	"time"

	"github.com/rs/zerolog/log"
	"golang.org/x/time/rate"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/catalog/extract"
	"github.com/jR4dh3y/BoxBox/backend/internal/catalog/models"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/fileutil"
)

// processing sends what owners consented to, folder by folder, to the chosen
// processor, within the monthly budget. With the processor off it does
// nothing and makes no requests.
type processing struct {
	c *CatalogService

	mu      sync.Mutex
	writeMu sync.Mutex
	loaded  bool
	cfg     models.Config
	limit   model.ProcessingLimit
	paused  bool
	source  model.ConfigSource
	client  models.Client
	state   model.ProcessingState
	consent map[int64][]catalog.DataKind
	queries map[string]cachedQuery
	// queryLimits caps how often any one user can trigger outbound query
	// embeddings, preventing a member from draining a paid model API.
	queryLimits map[string]*queryRate
	// globalGen and folderGen advance whenever derived data is forgotten,
	// consent is revoked or a folder is removed so in-flight responses cannot
	// write back deleted data.
	globalGen    uint64
	folderGen    map[int64]uint64
	activeFolder int64
	activeCancel context.CancelFunc
	rebuilding   bool
	syncedEmbed  string
	syncedRead   string
	activeWG     sync.WaitGroup
	// documents and photos are the search model's vectors for a few phrases,
	// used to tell scans and screenshots from photos without reading every image.
	documents, photos [][]float32

	wakeup chan struct{}
	sample mediaSampler
	thumbs mediaThumbnails
}

type cachedQuery struct {
	vector []float32
	at     time.Time
}

type queryRate struct {
	limiter *rate.Limiter
	last    time.Time
}

func newProcessing(c *CatalogService) *processing {
	return &processing{
		c:           c,
		wakeup:      make(chan struct{}, 1),
		sample:      newMediaSampler(),
		thumbs:      newMediaThumbnails(),
		queries:     map[string]cachedQuery{},
		queryLimits: map[string]*queryRate{},
		folderGen:   map[int64]uint64{},
	}
}

// cancelActive aborts the in-flight model call without discarding queued tasks,
// used when indexing is paused.
func (p *processing) cancelActive() {
	p.mu.Lock()
	cancel := p.activeCancel
	p.mu.Unlock()
	if cancel != nil {
		cancel()
	}
}

// beginRebuild stops new processor work, cancels any in-flight model request,
// drains the active worker and holds writeMu so Rebuild can recreate the catalog
// without late responses writing onto reused file IDs.
func (p *processing) beginRebuild() {
	p.mu.Lock()
	p.rebuilding = true
	p.globalGen++
	cancel := p.activeCancel
	p.mu.Unlock()
	if cancel != nil {
		cancel()
	}
	p.activeWG.Wait()
	p.writeMu.Lock()
}

func (p *processing) endRebuild() {
	p.writeMu.Unlock()
	p.mu.Lock()
	p.rebuilding = false
	p.mu.Unlock()
	p.wake()
}

func (p *processing) isPaused() bool {
	if p.c.isPaused() {
		return true
	}
	p.mu.Lock()
	paused := p.paused
	p.mu.Unlock()
	return paused
}

// invalidate cancels any in-flight work for folder (or all folders when 0) and
// advances its generation so late model responses cannot write back data.
func (p *processing) invalidate(folder int64) {
	p.mu.Lock()
	var cancel context.CancelFunc
	if folder == 0 {
		p.globalGen++
		cancel = p.activeCancel
	} else {
		p.folderGen[folder]++
		if p.activeFolder == folder {
			cancel = p.activeCancel
		}
	}
	p.mu.Unlock()
	if cancel != nil {
		cancel()
	}
}

// folderRemoved drops cached consent and invalidates any work for a removed
// folder so a later folder reusing its SQLite ID never inherits its consent.
func (p *processing) folderRemoved(id int64) {
	p.invalidate(id)
	p.writeMu.Lock()
	defer p.writeMu.Unlock()
	p.mu.Lock()
	delete(p.consent, id)
	p.folderGen[id]++
	cancel := context.CancelFunc(nil)
	if p.activeFolder == id {
		cancel = p.activeCancel
	}
	p.mu.Unlock()
	if cancel != nil {
		cancel()
	}
}

// folderAdded ensures a newly created folder starts with no cached consent.
func (p *processing) folderAdded(id int64) {
	p.mu.Lock()
	delete(p.consent, id)
	p.folderGen[id]++
	p.mu.Unlock()
}

func (p *processing) generation(folder int64) (uint64, uint64) {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.globalGen, p.folderGen[folder]
}

// stillValid reports whether work started at (gGen, fGen) for folder still has
// consent for every required kind and was not invalidated by a deletion.
func (p *processing) stillValid(folder int64, gGen, fGen uint64, required ...catalog.DataKind) bool {
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.client == nil || p.globalGen != gGen || p.folderGen[folder] != fGen {
		return false
	}
	kinds := p.consent[folder]
	if len(kinds) == 0 {
		return false
	}
	for _, k := range required {
		if !has(kinds, k) {
			return false
		}
	}
	return true
}

func (p *processing) setActive(folder int64, cancel context.CancelFunc) bool {
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.rebuilding || p.paused {
		return false
	}
	p.activeFolder = folder
	p.activeCancel = cancel
	return true
}

func (p *processing) clearActive() {
	p.mu.Lock()
	p.activeFolder = 0
	p.activeCancel = nil
	p.mu.Unlock()
}

// load reads the effective settings: the configuration file and environment
// win over what Settings saved.
func (p *processing) load(ctx context.Context) error {
	saved, err := p.c.store.Processing(ctx)
	if err != nil {
		return err
	}
	override := p.c.cfg.Processing
	cfg := models.Config{Provider: saved.Provider, Endpoint: saved.Endpoint, EmbedModel: saved.EmbedModel, ReadModel: saved.ReadModel, APIKey: override.APIKey}
	limit := model.ProcessingLimit{Requests: saved.MonthlyRequests, Tokens: saved.MonthlyTokens}
	if override.Source != "" {
		cfg = models.Config{Provider: catalog.Provider(override.Provider), Endpoint: override.Endpoint, EmbedModel: override.EmbedModel, ReadModel: override.ReadModel, APIKey: override.APIKey}
		limit = model.ProcessingLimit{Requests: override.MonthlyRequests, Tokens: override.MonthlyTokens}
	}
	if cfg.Provider == "" {
		cfg.Provider = catalog.ProviderOff
	}
	consent := map[int64][]catalog.DataKind{}
	if key := cfg.Key(); key != "" {
		if consent, err = p.c.store.Consent(ctx, key); err != nil {
			return err
		}
	}
	var client models.Client
	state := model.ProcessingState{Kind: model.ProcessingOff}
	if cfg.Provider != catalog.ProviderOff {
		switch err := cfg.Validate(); {
		case errors.Is(err, models.ErrNoKey):
			state = model.ProcessingState{Kind: model.ProcessingKeyMissing}
		case err != nil:
			state = model.ProcessingState{Kind: model.ProcessingUnreachable, Reason: err.Error()}
		default:
			client = models.New(cfg, p.c.cfg.Transport)
			state = model.ProcessingState{Kind: model.ProcessingIdle}
		}
	}
	p.mu.Lock()
	changedModel := p.cfg.VectorModel() != cfg.VectorModel()
	changedCfg := p.cfg != cfg
	p.loaded, p.cfg, p.limit, p.paused, p.source, p.client, p.state, p.consent = true, cfg, limit, saved.Paused, override.Source, client, state, consent
	if changedModel {
		p.documents, p.photos, p.queries = nil, nil, map[string]cachedQuery{}
	}
	if changedCfg {
		p.syncedEmbed, p.syncedRead = "", ""
	}
	p.mu.Unlock()
	return nil
}

func (p *processing) ensureLoaded() {
	p.mu.Lock()
	loaded := p.loaded
	p.mu.Unlock()
	if !loaded {
		if err := p.load(context.Background()); err != nil {
			log.Warn().Err(err).Msg("Could not read processing settings")
		}
	}
}

// key names where data goes now, or "" when processing is off.
func (p *processing) key() string {
	p.ensureLoaded()
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.cfg.Key()
}

func (p *processing) wake() {
	select {
	case p.wakeup <- struct{}{}:
	default:
	}
}

func (p *processing) kinds(folder int64) []catalog.DataKind {
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.client == nil {
		return nil
	}
	return p.consent[folder]
}

func has(kinds []catalog.DataKind, kind catalog.DataKind) bool {
	for _, k := range kinds {
		if k == kind {
			return true
		}
	}
	return false
}

var scanName = regexp.MustCompile(`(?i)(scan|screenshot|screen shot|receipt|invoice|document|letter|bill|statement|page|whiteboard|slide)`)

// doneFor records which processor and model did a task, so changing either
// does the work again while a restart does not.
func (p *processing) doneFor(task catalog.Task) string {
	p.mu.Lock()
	defer p.mu.Unlock()
	if task == catalog.TaskEmbed {
		return p.cfg.Key() + "|" + p.cfg.Defaults().EmbedModel
	}
	return p.cfg.Key() + "|" + p.cfg.Defaults().ReadModel
}

// consider queues what a newly read file may be sent for.
func (p *processing) consider(row catalog.Row, result extract.Result) {
	p.ensureLoaded()
	kinds := p.kinds(row.Folder)
	if len(kinds) == 0 || row.Hidden || row.InsideHidden {
		return
	}
	embed, read := false, false
	switch row.Kind {
	case catalog.KindImage:
		embed = has(kinds, catalog.SendPhotos)
		read = has(kinds, catalog.SendScans) && scanName.MatchString(row.Name)
	case catalog.KindVideo:
		embed = has(kinds, catalog.SendVideo)
		read = embed
	case catalog.KindAudio:
		embed = has(kinds, catalog.SendAudio)
		read = embed
	case catalog.KindPDF:
		embed = has(kinds, catalog.SendText) && len(result.Parts) > 0
		read = has(kinds, catalog.SendScans) && len(result.Scanned) > 0 && p.readsPDFs()
	default:
		embed = has(kinds, catalog.SendText) && len(result.Parts) > 0
	}
	ctx := p.c.ctx
	if read {
		_ = p.c.store.Queue(ctx, catalog.TaskRead, []int64{row.ID}, p.doneFor(catalog.TaskRead))
	}
	if embed {
		_ = p.c.store.Queue(ctx, catalog.TaskEmbed, []int64{row.ID}, p.doneFor(catalog.TaskEmbed))
	}
	if read || embed {
		p.wake()
	}
}

// readsPDFs reports whether the processor reads scanned PDF pages: the
// Gemini API takes a PDF whole. Model servers take images, and BoxBox does
// not render PDF pages.
func (p *processing) readsPDFs() bool {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.cfg.Provider == catalog.ProviderGemini
}

// consentChanged queues a folder's files again for what it may now send.
func (p *processing) consentChanged(folder int64) {
	if err := p.load(p.c.ctx); err != nil {
		log.Warn().Err(err).Msg("Could not read processing settings")
		return
	}
	go p.replan(folder)
}

func (p *processing) replan(folder int64) {
	ctx := p.c.ctx
	var after int64
	for ctx.Err() == nil {
		rows, err := p.c.store.FolderFiles(ctx, folder, after, 500)
		if err != nil || len(rows) == 0 {
			break
		}
		for _, row := range rows {
			after = row.ID
			parts, _ := p.c.store.Parts(ctx, row.ID)
			result := extract.Result{Details: row.Details}
			for _, part := range parts {
				if part.Source != catalog.SourceOCR && part.Source != catalog.SourceSpeech {
					result.Parts = append(result.Parts, part)
				}
			}
			if row.Kind == catalog.KindPDF && len(result.Parts) == 0 {
				result.Scanned = []int{1}
			}
			p.consider(row, result)
		}
	}
	p.c.statusChanged()
}

// budget reports whether this month's limit leaves room for another request.
func (p *processing) budget(ctx context.Context) (bool, error) {
	p.mu.Lock()
	limit, key := p.limit, p.cfg.Key()
	p.mu.Unlock()
	if limit.Requests == 0 && limit.Tokens == 0 {
		return true, nil
	}
	usage, err := p.c.store.Usage(ctx, catalog.Month(time.Now()), key)
	if err != nil {
		return false, err
	}
	return (limit.Requests == 0 || usage.Requests < limit.Requests) && (limit.Tokens == 0 || usage.Tokens < limit.Tokens), nil
}

func (p *processing) record(ctx context.Context, usage models.Usage) {
	if usage.Requests == 0 {
		return
	}
	if err := p.c.store.AddUsage(ctx, catalog.Month(time.Now()), p.key(), usage.Requests, usage.Tokens, usage.Bytes); err != nil {
		log.Warn().Err(err).Msg("Could not record processing usage")
	}
}

func (p *processing) setState(state model.ProcessingState) {
	p.mu.Lock()
	changed := p.state != state
	p.state = state
	p.mu.Unlock()
	if changed {
		p.c.statusChanged()
	}
}

// syncModelSettings requeues existing consented files when the configured
// processor or model changed (for example, editing processing.embed_model and
// restarting).
func (p *processing) syncModelSettings(ctx context.Context) {
	embedDone := p.doneFor(catalog.TaskEmbed)
	readDone := p.doneFor(catalog.TaskRead)
	p.mu.Lock()
	if p.client == nil || (p.syncedEmbed == embedDone && p.syncedRead == readDone) {
		p.mu.Unlock()
		return
	}
	p.mu.Unlock()
	prevEmbed, _ := p.c.store.Setting(ctx, "planned_embed", "")
	prevRead, _ := p.c.store.Setting(ctx, "planned_read", "")
	if prevEmbed != embedDone || prevRead != readDone {
		var approved []int64
		for _, f := range p.c.folderList() {
			if len(p.kinds(f.ID)) > 0 {
				approved = append(approved, f.ID)
			}
		}
		if err := p.c.store.RequeueStaleTasks(ctx, approved, embedDone, readDone); err != nil {
			log.Warn().Err(err).Msg("Could not requeue tasks for new processing model")
			return
		}
		for _, id := range approved {
			p.replan(id)
		}
		if ctx.Err() != nil {
			return
		}
		_ = p.c.store.SetSetting(ctx, "planned_embed", embedDone)
		_ = p.c.store.SetSetting(ctx, "planned_read", readDone)
	}
	p.mu.Lock()
	p.syncedEmbed, p.syncedRead = embedDone, readDone
	p.mu.Unlock()
}

// run works through the queue whenever processing is on and allowed.
func (p *processing) run() {
	p.ensureLoaded()
	ctx := p.c.ctx
	for ctx.Err() == nil {
		p.mu.Lock()
		client, paused, rebuilding := p.client, p.paused, p.rebuilding
		p.mu.Unlock()
		if client == nil || paused || rebuilding || p.c.isPaused() {
			if paused && client != nil {
				p.setState(model.ProcessingState{Kind: model.ProcessingPaused})
			}
			p.idle(ctx, 5*time.Minute)
			continue
		}
		p.syncModelSettings(ctx)
		ok, err := p.budget(ctx)
		if err != nil || !ok {
			p.setState(model.ProcessingState{Kind: model.ProcessingLimitHit})
			p.idle(ctx, 10*time.Minute)
			continue
		}
		task, ids := catalog.TaskRead, []int64(nil)
		if ids, err = p.c.store.Next(ctx, catalog.TaskRead, 1); err == nil && len(ids) == 0 {
			task = catalog.TaskEmbed
			ids, err = p.c.store.Next(ctx, catalog.TaskEmbed, 1)
		}
		if err != nil || len(ids) == 0 {
			p.setState(model.ProcessingState{Kind: model.ProcessingIdle})
			p.idle(ctx, time.Minute)
			continue
		}
		waiting, _ := p.c.store.Waiting(ctx)
		p.setState(model.ProcessingState{Kind: model.ProcessingWorking, Waiting: waiting})
		if err := p.perform(ctx, client, task, ids[0]); err != nil {
			if errors.Is(err, errNoConsent) {
				_ = p.c.store.DropTask(ctx, ids[0], task)
				continue
			}
			if errors.Is(err, errStaleWork) || errors.Is(err, context.Canceled) {
				continue
			}
			if errors.Is(err, models.ErrUnreachable) {
				p.setState(model.ProcessingState{Kind: model.ProcessingUnreachable, Reason: err.Error()})
				p.idle(ctx, time.Minute)
				continue
			}
			log.Debug().Err(err).Int64("file", ids[0]).Str("task", string(task)).Msg("Processing failed")
			_ = p.c.store.Finish(ctx, ids[0], task, p.doneFor(task), err)
			continue
		}
		_ = p.c.store.Finish(ctx, ids[0], task, p.doneFor(task), nil)
		p.c.changed()
	}
}

func (p *processing) idle(ctx context.Context, d time.Duration) {
	select {
	case <-ctx.Done():
	case <-p.wakeup:
	case <-time.After(d):
	}
}

// source opens a queued file as the account that indexes its folder, and
// checks that consent still covers it.
type queuedFile struct {
	row       catalog.Row
	kinds     []catalog.DataKind
	file      *os.File
	info      os.FileInfo
	globalGen uint64
	folderGen uint64
}

var (
	errNoConsent = errors.New("this folder no longer sends this file")
	errStaleWork = errors.New("processing was cancelled or forgotten while in flight")
)

func (p *processing) open(ctx context.Context, id int64) (*queuedFile, error) {
	rows, err := p.c.store.Rows(ctx, []int64{id})
	if err != nil || len(rows) == 0 {
		return nil, errNoConsent
	}
	row := rows[0]
	gGen, fGen := p.generation(row.Folder)
	kinds := p.kinds(row.Folder)
	f, ok := p.c.folder(row.Folder)
	if len(kinds) == 0 || !ok || row.Hidden || row.InsideHidden {
		return nil, errNoConsent
	}
	opened, info, err := f.openRow(row)
	if err != nil {
		if errors.Is(err, errStaleRow) {
			return nil, errStaleWork
		}
		return nil, err
	}
	file, ok := opened.(*os.File)
	if !ok {
		_ = opened.Close()
		return nil, ErrThumbnailUnsupported
	}
	return &queuedFile{row: row, kinds: kinds, file: file, info: info, globalGen: gGen, folderGen: fGen}, nil
}

var filesystemUnavailable = errors.New("the folder is unavailable")

func (p *processing) perform(ctx context.Context, client models.Client, task catalog.Task, id int64) error {
	if p.c.isPaused() {
		return context.Canceled
	}
	p.mu.Lock()
	if p.rebuilding || p.paused {
		p.mu.Unlock()
		return context.Canceled
	}
	p.activeWG.Add(1)
	p.mu.Unlock()
	defer p.activeWG.Done()

	workCtx, cancel := context.WithCancel(ctx)
	defer cancel()
	q, err := p.open(workCtx, id)
	if err != nil {
		return err
	}
	defer q.file.Close()
	if !p.setActive(q.row.Folder, cancel) {
		return context.Canceled
	}
	defer p.clearActive()
	if p.isPaused() {
		return context.Canceled
	}
	if !p.stillValid(q.row.Folder, q.globalGen, q.folderGen) {
		return errStaleWork
	}
	if task == catalog.TaskRead {
		return p.read(workCtx, client, q)
	}
	return p.embed(workCtx, client, q)
}

const (
	embedImageSize = 768
	readImageSize  = 1600
	maxFrames      = 24
	chunkLength    = 30 * time.Second
	maxTranscript  = 30 * time.Minute
)

// image renders a file's picture, scaled down, as a JPEG to send.
func (p *processing) image(ctx context.Context, q *queuedFile, size int) (*models.Media, error) {
	if _, err := q.file.Seek(0, io.SeekStart); err != nil {
		return nil, err
	}
	info := fileutil.ToFileInfo(q.row.Name, q.row.Rel, q.info)
	data, err := p.thumbs.render(ctx, q.file, &info, size, size)
	if err != nil {
		return nil, err
	}
	return &models.Media{Mime: "image/jpeg", Data: data}, nil
}

// moments spreads up to n points across a recording of length d.
func moments(d time.Duration, every time.Duration, n int) []time.Duration {
	if d <= 0 {
		return []time.Duration{0}
	}
	step := max(every, d/time.Duration(n))
	var at []time.Duration
	for t := time.Duration(0); t < d && len(at) < n; t += step {
		at = append(at, t)
	}
	return at
}

func (p *processing) embed(ctx context.Context, client models.Client, q *queuedFile) error {
	model := p.vectorModel()
	inputs := client.Inputs()
	var items []models.Item
	var vectors []catalog.Vector
	var sources []catalog.Source
	add := func(item models.Item, v catalog.Vector) {
		items = append(items, item)
		vectors = append(vectors, v)
	}
	if has(q.kinds, catalog.SendText) || q.row.Kind == catalog.KindAudio || q.row.Kind == catalog.KindVideo || q.row.Kind == catalog.KindImage {
		parts, err := p.c.store.Parts(ctx, q.row.ID)
		if err != nil {
			return err
		}
		for _, part := range parts {
			// Words read from a photo or a recording go with that media's consent.
			if part.Source != catalog.SourceOCR && part.Source != catalog.SourceSpeech && !has(q.kinds, catalog.SendText) {
				continue
			}
			add(models.Item{Purpose: models.Document, Title: q.row.Name, Text: part.Body}, catalog.Vector{Source: part.Source, Page: part.Page, At: part.At})
		}
		sources = append(sources, catalog.SourceText, catalog.SourcePDF, catalog.SourceTags, catalog.SourceOCR, catalog.SourceSpeech)
	}
	switch q.row.Kind {
	case catalog.KindImage:
		if inputs.Image && has(q.kinds, catalog.SendPhotos) {
			media, err := p.image(ctx, q, embedImageSize)
			if err == nil {
				add(models.Item{Purpose: models.Document, Media: media}, catalog.Vector{Source: catalog.SourceMedia, At: -1})
			}
		}
	case catalog.KindVideo:
		if inputs.Image && has(q.kinds, catalog.SendVideo) {
			demuxer := mediaDemuxer(q.row.Name)
			for _, at := range moments(q.row.Duration, 10*time.Second, maxFrames) {
				if ctx.Err() != nil || p.isPaused() {
					return context.Canceled
				}
				data, err := p.sample.frame(ctx, q.file, demuxer, at, embedImageSize)
				if err == nil && len(data) > 0 {
					add(models.Item{Purpose: models.Document, Media: &models.Media{Mime: "image/jpeg", Data: data}}, catalog.Vector{Source: catalog.SourceMedia, At: at})
				}
			}
		}
	case catalog.KindAudio:
		if inputs.Audio && has(q.kinds, catalog.SendAudio) {
			demuxer := mediaDemuxer(q.row.Name)
			if q.row.Duration > 0 {
				for _, at := range moments(q.row.Duration, chunkLength, 10) {
					if ctx.Err() != nil || p.isPaused() {
						return context.Canceled
					}
					data, err := p.sample.audio(ctx, q.file, demuxer, at, chunkLength)
					if err == nil && len(data) > 44 {
						add(models.Item{Purpose: models.Document, Media: &models.Media{Mime: "audio/wav", Data: data}}, catalog.Vector{Source: catalog.SourceMedia, At: at})
					}
				}
			} else {
				for at := time.Duration(0); at < 10*chunkLength; at += chunkLength {
					if ctx.Err() != nil || p.isPaused() {
						return context.Canceled
					}
					data, err := p.sample.audio(ctx, q.file, demuxer, at, chunkLength)
					if err != nil || len(data) <= 44 {
						break
					}
					add(models.Item{Purpose: models.Document, Media: &models.Media{Mime: "audio/wav", Data: data}}, catalog.Vector{Source: catalog.SourceMedia, At: at})
				}
			}
		}
	}
	sources = append(sources, catalog.SourceMedia)
	if len(items) == 0 {
		return nil
	}
	for start := 0; start < len(items); start += 8 {
		if ctx.Err() != nil || p.isPaused() {
			return context.Canceled
		}
		end := min(start+8, len(items))
		if ok, err := p.budget(ctx); err != nil || !ok {
			return fmt.Errorf("%w: monthly limit reached", models.ErrUnreachable)
		}
		values, usage, err := client.Embed(ctx, items[start:end])
		p.record(ctx, usage)
		if errors.Is(err, models.ErrUnsupported) {
			// Drop what the model refused and keep the rest.
			for i := start; i < end; i++ {
				vectors[i].Values = nil
			}
			continue
		}
		if err != nil {
			return err
		}
		for i, v := range values {
			vectors[start+i].Values = v
		}
	}
	kept := vectors[:0]
	for _, v := range vectors {
		if v.Values != nil {
			kept = append(kept, v)
		}
	}
	p.writeMu.Lock()
	if ctx.Err() != nil || !p.stillValid(q.row.Folder, q.globalGen, q.folderGen) {
		p.writeMu.Unlock()
		return errStaleWork
	}
	stored, err := p.c.store.SetVectorsForRow(ctx, q.row, model, sources, kept)
	p.writeMu.Unlock()
	if err != nil {
		return err
	}
	if !stored {
		return errStaleWork
	}
	// A photo that looks like a page gets read for its words.
	if q.row.Kind == catalog.KindImage && has(q.kinds, catalog.SendScans) {
		for _, v := range kept {
			if v.Source == catalog.SourceMedia && p.looksLikeText(ctx, client, v.Values) {
				p.writeMu.Lock()
				if ctx.Err() == nil && p.stillValid(q.row.Folder, q.globalGen, q.folderGen, catalog.SendScans) {
					_ = p.c.store.Queue(ctx, catalog.TaskRead, []int64{q.row.ID}, p.doneFor(catalog.TaskRead))
					p.wake()
				}
				p.writeMu.Unlock()
			}
		}
	}
	return nil
}

func (p *processing) vectorModel() string {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.cfg.VectorModel()
}

var (
	textPhrases  = []string{"a scanned document page", "a screenshot of an app with text", "a receipt", "a printed letter", "a page of handwritten notes", "a slide with text"}
	photoPhrases = []string{"a photo of people", "a landscape photo", "a photo of an animal", "a photo of food", "a photo of a city street", "a photo of a room"}
)

// looksLikeText compares an image's vector with phrases describing pages
// and photos, so only images likely to hold words cost a reading request.
func (p *processing) looksLikeText(ctx context.Context, client models.Client, image []float32) bool {
	p.mu.Lock()
	documents, photos := p.documents, p.photos
	p.mu.Unlock()
	if documents == nil {
		if ctx.Err() != nil || p.isPaused() {
			return false
		}
		items := make([]models.Item, 0, len(textPhrases)+len(photoPhrases))
		for _, phrase := range append(append([]string{}, textPhrases...), photoPhrases...) {
			items = append(items, models.Item{Purpose: models.Query, Text: phrase})
		}
		values, usage, err := client.Embed(ctx, items)
		p.record(ctx, usage)
		if err != nil || len(values) != len(items) {
			return false
		}
		documents, photos = values[:len(textPhrases)], values[len(textPhrases):]
		p.mu.Lock()
		p.documents, p.photos = documents, photos
		p.mu.Unlock()
	}
	best := func(set [][]float32) float32 {
		top := float32(-2)
		for _, v := range set {
			top = max(top, cosine(image, v))
		}
		return top
	}
	return best(documents) > best(photos)
}

func cosine(a, b []float32) float32 {
	if len(a) != len(b) {
		return -2
	}
	a = catalog.Normalize(append([]float32(nil), a...))
	b = catalog.Normalize(append([]float32(nil), b...))
	var sum float32
	for i := range a {
		sum += a[i] * b[i]
	}
	return sum
}

func (p *processing) read(ctx context.Context, client models.Client, q *queuedFile) error {
	var parts []catalog.Part
	var source catalog.Source
	var required catalog.DataKind
	switch q.row.Kind {
	case catalog.KindImage:
		if !has(q.kinds, catalog.SendScans) {
			return nil
		}
		required = catalog.SendScans
		source = catalog.SourceOCR
		media, err := p.image(ctx, q, readImageSize)
		if err != nil {
			return err
		}
		if ctx.Err() != nil || p.isPaused() {
			return context.Canceled
		}
		text, usage, err := client.ReadImage(ctx, *media)
		p.record(ctx, usage)
		if err != nil {
			return err
		}
		if text != "" {
			parts = append(parts, catalog.Part{Source: source, At: -1, Body: text})
		}
	case catalog.KindPDF:
		if !has(q.kinds, catalog.SendScans) || q.info.Size() > 20<<20 {
			return nil
		}
		required = catalog.SendScans
		source = catalog.SourceOCR
		data, err := io.ReadAll(io.NewSectionReader(q.file, 0, q.info.Size()))
		if err != nil {
			return err
		}
		text, usage, err := client.ReadImage(ctx, models.Media{Mime: "application/pdf", Data: data})
		p.record(ctx, usage)
		if err != nil {
			return err
		}
		if text != "" {
			parts = append(parts, catalog.Part{Source: source, At: -1, Body: text})
		}
	case catalog.KindAudio, catalog.KindVideo:
		kind := catalog.SendAudio
		if q.row.Kind == catalog.KindVideo {
			kind = catalog.SendVideo
		}
		if !has(q.kinds, kind) {
			return nil
		}
		required = kind
		source = catalog.SourceSpeech
		demuxer := mediaDemuxer(q.row.Name)
		length := min(q.row.Duration, maxTranscript)
		if length <= 0 {
			length = maxTranscript
		}
		for at := time.Duration(0); at < length; at += chunkLength {
			if ctx.Err() != nil || p.isPaused() {
				return context.Canceled
			}
			if ok, err := p.budget(ctx); err != nil || !ok {
				return fmt.Errorf("%w: monthly limit reached", models.ErrUnreachable)
			}
			wav, err := p.sample.audio(ctx, q.file, demuxer, at, chunkLength)
			if err != nil || len(wav) <= 44 {
				break
			}
			if ctx.Err() != nil || p.isPaused() {
				return context.Canceled
			}
			text, usage, err := client.Transcribe(ctx, wav)
			p.record(ctx, usage)
			if errors.Is(err, models.ErrUnsupported) {
				return nil
			}
			if err != nil {
				return err
			}
			if text = strings.TrimSpace(text); text != "" {
				parts = append(parts, catalog.Part{Source: source, At: at, Body: text})
			}
		}
	default:
		return nil
	}
	p.writeMu.Lock()
	if ctx.Err() != nil || !p.stillValid(q.row.Folder, q.globalGen, q.folderGen, required) {
		p.writeMu.Unlock()
		return errStaleWork
	}
	stored, err := p.c.store.AddPartsForRow(ctx, q.row, []catalog.Source{source}, parts)
	if err == nil && stored && len(parts) > 0 {
		_ = p.c.store.Queue(ctx, catalog.TaskEmbed, []int64{q.row.ID}, "")
		p.wake()
	}
	p.writeMu.Unlock()
	if err != nil {
		return err
	}
	if !stored {
		return errStaleWork
	}
	return nil
}

func (p *processing) allowQuery(username string) bool {
	now := time.Now()
	p.mu.Lock()
	defer p.mu.Unlock()
	if len(p.queryLimits) > 256 {
		for user, entry := range p.queryLimits {
			if now.Sub(entry.last) > 10*time.Minute {
				delete(p.queryLimits, user)
			}
		}
	}
	entry, ok := p.queryLimits[username]
	if !ok {
		entry = &queryRate{limiter: rate.NewLimiter(rate.Every(3*time.Second), 5)}
		p.queryLimits[username] = entry
	}
	entry.last = now
	return entry.limiter.Allow()
}

// embedQuery turns a search into a vector, caching recent searches and rate
// limiting uncached outbound embedding requests per user.
func (p *processing) embedQuery(ctx context.Context, username, text string) ([]float32, model.MeaningState) {
	p.ensureLoaded()
	p.mu.Lock()
	client, paused := p.client, p.paused
	cached, hit := p.queries[text]
	p.mu.Unlock()
	if client == nil {
		return nil, model.MeaningOff
	}
	if hit && time.Since(cached.at) < 10*time.Minute {
		return cached.vector, model.MeaningOn
	}
	if paused {
		return nil, model.MeaningOff
	}
	if !p.allowQuery(username) {
		return nil, model.MeaningLimit
	}
	if ok, err := p.budget(ctx); err != nil || !ok {
		return nil, model.MeaningLimit
	}
	ctx, cancel := context.WithTimeout(ctx, 15*time.Second)
	defer cancel()
	values, usage, err := client.Embed(ctx, []models.Item{{Purpose: models.Query, Text: text}})
	p.record(ctx, usage)
	if err != nil || len(values) != 1 {
		return nil, model.MeaningUnavailable
	}
	p.mu.Lock()
	if len(p.queries) > 256 {
		p.queries = map[string]cachedQuery{}
	}
	p.queries[text] = cachedQuery{vector: values[0], at: time.Now()}
	p.mu.Unlock()
	return values[0], model.MeaningOn
}
