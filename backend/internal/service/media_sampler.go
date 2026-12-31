package service

import (
	"bytes"
	"context"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"time"
)

// mediaSampler cuts what a processor needs out of audio and video with the
// FFmpeg the image already ships for thumbnails: still frames, and stretches
// of sound as 16 kHz mono WAV. Each run is bounded like a thumbnail.
type mediaSampler struct {
	ffmpeg, prlimit string
}

func newMediaSampler() mediaSampler {
	if runtime.GOOS != "linux" {
		return mediaSampler{}
	}
	ffmpeg, _ := exec.LookPath("ffmpeg")
	prlimit, _ := exec.LookPath("prlimit")
	return mediaSampler{ffmpeg: ffmpeg, prlimit: prlimit}
}

func (m mediaSampler) available() bool { return m.ffmpeg != "" && m.prlimit != "" }

// mediaDemuxer names FFmpeg's demuxer for a file, so FFmpeg never guesses
// from untrusted bytes. Empty means BoxBox does not sample this kind.
func mediaDemuxer(name string) string {
	switch strings.ToLower(filepath.Ext(name)) {
	case ".mp4", ".m4v", ".mov", ".m4a", ".m4b", ".3gp":
		return "mov"
	case ".mkv", ".webm", ".mka":
		return "matroska"
	case ".avi":
		return "avi"
	case ".mp3":
		return "mp3"
	case ".flac":
		return "flac"
	case ".wav":
		return "wav"
	case ".ogg", ".oga", ".opus":
		return "ogg"
	case ".aac":
		return "aac"
	}
	return ""
}

const (
	maxSampleBytes  = 16 << 20
	sampleTimeout   = 30 * time.Second
	sampleAddrSpace = 512 << 20
)

func (m mediaSampler) run(ctx context.Context, source *os.File, demuxer string, input, output []string) ([]byte, error) {
	if !m.available() {
		return nil, ErrThumbnailUnavailable
	}
	if _, err := source.Seek(0, io.SeekStart); err != nil {
		return nil, err
	}
	ctx, cancel := context.WithTimeout(ctx, sampleTimeout)
	defer cancel()
	args := []string{
		fmt.Sprintf("--as=%d", sampleAddrSpace), "--cpu=30", "--stack=2097152", "--core=0", "--",
		m.ffmpeg, "-nostdin", "-loglevel", "error", "-max_alloc", "67108864", "-protocol_whitelist", "fd",
		"-f", demuxer, "-probesize", "8388608", "-analyzeduration", "3000000", "-max_streams", "32", "-threads", "1",
	}
	if demuxer == "mov" {
		args = append(args, "-enable_drefs", "0")
	}
	args = append(args, input...)
	args = append(args, "-fd", "3", "-i", "fd:")
	args = append(args, output...)
	cmd := exec.CommandContext(ctx, m.prlimit, args...)
	cmd.Env = []string{"LANG=C", "MALLOC_ARENA_MAX=1"}
	cmd.ExtraFiles = []*os.File{source}
	var stderr bytes.Buffer
	cmd.Stderr = &limitedWriter{w: &stderr, left: 2048}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		return nil, err
	}
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	data, err := io.ReadAll(io.LimitReader(stdout, maxSampleBytes+1))
	if err != nil || len(data) > maxSampleBytes {
		_ = cmd.Process.Kill()
		_ = cmd.Wait()
		return nil, fmt.Errorf("sample too large or unreadable")
	}
	if err := cmd.Wait(); err != nil {
		return nil, fmt.Errorf("ffmpeg: %v: %s", err, strings.TrimSpace(stderr.String()))
	}
	return data, nil
}

// frame returns one JPEG still at about at, scaled to fit size.
func (m mediaSampler) frame(ctx context.Context, source *os.File, demuxer string, at time.Duration, size int) ([]byte, error) {
	scale := fmt.Sprintf("scale=w='min(%d,iw)':h='min(%d,ih)':force_original_aspect_ratio=decrease,setsar=1", size, size)
	return m.run(ctx, source, demuxer,
		[]string{"-ss", fmt.Sprintf("%.3f", at.Seconds())},
		[]string{"-map", "0:V:0", "-frames:v", "1", "-vf", scale, "-c:v", "mjpeg", "-q:v", "4", "-f", "image2pipe", "pipe:1"})
}

// audio returns a stretch of the first audio track as 16 kHz mono WAV.
func (m mediaSampler) audio(ctx context.Context, source *os.File, demuxer string, start, length time.Duration) ([]byte, error) {
	return m.run(ctx, source, demuxer,
		[]string{"-ss", fmt.Sprintf("%.3f", start.Seconds()), "-t", fmt.Sprintf("%.3f", length.Seconds())},
		[]string{"-map", "0:a:0", "-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "-f", "wav", "pipe:1"})
}

type limitedWriter struct {
	w    io.Writer
	left int
}

func (l *limitedWriter) Write(p []byte) (int, error) {
	if l.left > 0 {
		n := min(len(p), l.left)
		_, _ = l.w.Write(p[:n])
		l.left -= n
	}
	return len(p), nil
}
