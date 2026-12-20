package main

import (
	"io/fs"
	"os"
	"sync/atomic"
	"syscall"

	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/spf13/afero"
)

const demoBytes = 50_000_000

// A cumulative budget covers writes by background copies and ZIP jobs too.
type demoFS struct {
	filesystem.FS
	temp      string
	remaining atomic.Int64
	entries   atomic.Int64
}

func (d *demoFS) Symlink(string, string) error    { return fs.ErrPermission }
func (d *demoFS) Chmod(string, fs.FileMode) error { return fs.ErrPermission }
func (d *demoFS) Mkdir(name string, mode fs.FileMode) error {
	if d.entries.Add(1) > 1000 {
		return syscall.ENOSPC
	}
	return d.FS.Mkdir(name, mode)
}
func (d *demoFS) OpenFile(name string, flags int, mode fs.FileMode) (afero.File, error) {
	if flags&(os.O_WRONLY|os.O_RDWR) == 0 {
		return d.FS.OpenFile(name, flags, mode)
	}
	if d.entries.Add(1) > 1000 {
		return nil, syscall.ENOSPC
	}
	f, err := d.FS.OpenFile(name, flags, mode)
	if err != nil {
		return nil, err
	}
	return &budgetFile{File: f, d: d}, nil
}
func (d *demoFS) ChmodFile(f afero.File, mode fs.FileMode) error {
	if file, ok := f.(*budgetFile); ok {
		return d.FS.ChmodFile(file.File, mode)
	}
	return fs.ErrPermission
}

type budgetFile struct {
	afero.File
	d *demoFS
}

func charge(counter *atomic.Int64, n int64) bool {
	if counter.Add(-n) < 0 {
		counter.Add(n)
		return false
	}
	return true
}
func (f *budgetFile) Write(p []byte) (int, error) {
	if !charge(&f.d.remaining, int64(len(p))) {
		return 0, syscall.ENOSPC
	}
	return f.File.Write(p)
}
func (f *budgetFile) WriteString(t string) (int, error)  { return f.Write([]byte(t)) }
func (f *budgetFile) WriteAt([]byte, int64) (int, error) { return 0, fs.ErrPermission }
func (f *budgetFile) Truncate(int64) error               { return fs.ErrPermission }

func (f *budgetFile) Fd() uintptr { return f.File.(*os.File).Fd() }
func (d *demoFS) MkdirAll(name string, mode fs.FileMode) error {
	if d.entries.Add(1) > 1000 {
		return syscall.ENOSPC
	}
	return d.FS.MkdirAll(name, mode)
}
func (d *demoFS) MkdirAllWithin(root, name string, mode fs.FileMode) error {
	if d.entries.Add(1) > 1000 {
		return syscall.ENOSPC
	}
	return d.FS.MkdirAllWithin(root, name, mode)
}
