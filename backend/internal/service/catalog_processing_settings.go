package service

import (
	"context"
	"errors"
	"fmt"
	"time"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/catalog/models"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

// ProcessingInput is the owner's choice of processor from Settings.
type ProcessingInput struct {
	Provider   catalog.Provider
	Endpoint   string
	EmbedModel string
	ReadModel  string
	Limit      model.ProcessingLimit
}

func (in ProcessingInput) config(key string) models.Config {
	return models.Config{Provider: in.Provider, Endpoint: in.Endpoint, EmbedModel: in.EmbedModel, ReadModel: in.ReadModel, APIKey: key}
}

// ProcessingStatus describes who processes data and what goes there.
func (c *CatalogService) ProcessingStatus(ctx context.Context, actor string) (model.ProcessingStatus, error) {
	if err := c.requireOwner(actor); err != nil {
		return model.ProcessingStatus{}, err
	}
	p := c.proc
	p.ensureLoaded()
	p.mu.Lock()
	cfg, limit, paused, source, state, client := p.cfg, p.limit, p.paused, p.source, p.state, p.client
	consent := p.consent
	p.mu.Unlock()
	shown := cfg.Defaults()
	status := model.ProcessingStatus{
		Provider: cfg.Provider, KeySet: cfg.APIKey != "", ManagedBy: source, Paused: paused, Limit: limit, State: state, Sends: []model.ProcessingSend{},
	}
	if cfg.Provider != catalog.ProviderOff {
		status.Endpoint, status.EmbedModel, status.ReadModel = shown.Endpoint, shown.EmbedModel, shown.ReadModel
		where, host := cfg.Where()
		status.Destination = &model.ProcessingDestination{Kind: string(where), Host: host}
	}
	if client != nil {
		inputs := client.Inputs()
		status.Inputs = model.ProcessingInputs{Image: inputs.Image, Audio: inputs.Audio}
	}
	usage, err := c.store.Usage(ctx, catalog.Month(time.Now()), cfg.Key())
	if err != nil {
		return status, err
	}
	status.Usage = model.ProcessingUsage{Month: usage.Month, Requests: usage.Requests, Tokens: usage.Tokens, BytesSent: usage.BytesSent}
	if state.Kind == model.ProcessingWorking || state.Kind == model.ProcessingIdle {
		if waiting, err := c.store.Waiting(ctx); err == nil {
			status.State.Waiting = waiting
		}
	}
	for _, f := range c.folderList() {
		if kinds := consent[f.ID]; len(kinds) > 0 && client != nil {
			status.Sends = append(status.Sends, model.ProcessingSend{FolderID: f.ID, Path: f.Path, Kinds: kinds})
		}
	}
	return status, nil
}

// SetProcessing saves the owner's processor. Changing where data goes asks
// for consent again: what a folder agreed to send one server does not carry
// over to another.
func (c *CatalogService) SetProcessing(ctx context.Context, actor string, in ProcessingInput) error {
	if err := c.requireOwner(actor); err != nil {
		return err
	}
	if c.cfg.Processing.Source != "" {
		return ErrProcessingLocked
	}
	if in.Limit.Requests < 0 || in.Limit.Tokens < 0 {
		return fmt.Errorf("%w: limits cannot be negative", ErrCatalogInvalid)
	}
	cfg := in.config(c.cfg.Processing.APIKey)
	if err := cfg.Validate(); err != nil && !errors.Is(err, models.ErrNoKey) {
		return fmt.Errorf("%w: %v", ErrCatalogInvalid, err)
	}
	saved, err := c.store.Processing(ctx)
	if err != nil {
		return err
	}
	saved.Provider, saved.Endpoint, saved.EmbedModel, saved.ReadModel = in.Provider, in.Endpoint, in.EmbedModel, in.ReadModel
	saved.MonthlyRequests, saved.MonthlyTokens, saved.UpdatedBy = in.Limit.Requests, in.Limit.Tokens, actor
	c.proc.invalidate(0)
	if err := c.store.SetProcessing(ctx, saved); err != nil {
		return err
	}
	if err := c.store.DropQueued(ctx); err != nil {
		return err
	}
	if err := c.proc.load(ctx); err != nil {
		return err
	}
	// Folders that already agreed to send to this processor resume.
	for _, f := range c.folderList() {
		if len(c.proc.kinds(f.ID)) > 0 {
			go c.proc.replan(f.ID)
		}
	}
	c.proc.wake()
	c.statusChanged()
	return nil
}

// SetProcessingPaused stops or resumes sending.
func (c *CatalogService) SetProcessingPaused(ctx context.Context, actor string, paused bool) error {
	if err := c.requireOwner(actor); err != nil {
		return err
	}
	saved, err := c.store.Processing(ctx)
	if err != nil {
		return err
	}
	saved.Paused, saved.UpdatedBy = paused, actor
	c.proc.invalidate(0)
	if err := c.store.SetProcessing(ctx, saved); err != nil {
		return err
	}
	if err := c.proc.load(ctx); err != nil {
		return err
	}
	c.proc.wake()
	c.statusChanged()
	return nil
}

// TestProcessing asks a processor which of the models it has, without saving.
func (c *CatalogService) TestProcessing(ctx context.Context, actor string, in ProcessingInput) (models.Check, error) {
	if err := c.requireOwner(actor); err != nil {
		return models.Check{}, err
	}
	cfg := in.config(c.cfg.Processing.APIKey)
	if c.cfg.Processing.Source != "" {
		cfg = models.Config{Provider: catalog.Provider(c.cfg.Processing.Provider), Endpoint: c.cfg.Processing.Endpoint, EmbedModel: c.cfg.Processing.EmbedModel, ReadModel: c.cfg.Processing.ReadModel, APIKey: c.cfg.Processing.APIKey}
	}
	if cfg.Provider == catalog.ProviderOff {
		return models.Check{}, fmt.Errorf("%w: choose a processor", ErrCatalogInvalid)
	}
	if err := cfg.Validate(); err != nil {
		return models.Check{}, fmt.Errorf("%w: %v", ErrCatalogInvalid, err)
	}
	ctx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	return models.New(cfg, c.cfg.Transport).Check(ctx)
}
