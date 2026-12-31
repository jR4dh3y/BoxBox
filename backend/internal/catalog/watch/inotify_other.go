//go:build !linux

package watch

import "os"

const (
	Create     = 1 << iota
	Delete     = 1 << iota
	Written    = 1 << iota
	MovedFrom  = 1 << iota
	MovedTo    = 1 << iota
	DeleteSelf = 1 << iota
	MoveSelf   = 1 << iota
	Attrib     = 1 << iota
	IsDir      = 1 << iota
	Overflow   = 1 << iota
	Ignored    = 1 << iota
	Unmount    = 1 << iota

	Mask = Create | Delete | Written | MovedFrom | MovedTo | DeleteSelf | MoveSelf
)

// Inotify does not exist here; New always fails and the catalog polls.
type Inotify struct{}

func New() (*Inotify, error) { return nil, ErrUnsupported }

func (n *Inotify) File() *os.File          { return nil }
func (n *Inotify) Remove(int)              {}
func (n *Inotify) Run(func([]Event)) error { return ErrUnsupported }
func (n *Inotify) Close() error            { return nil }
func (n *Inotify) Release()                {}
func IsLimit(error) bool                   { return false }
