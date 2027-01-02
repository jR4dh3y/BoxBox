//go:build linux

package watch

import (
	"bytes"
	"errors"
	"fmt"
	"os"
	"sync"
	"unsafe"

	"golang.org/x/sys/unix"
)

// Masks the catalog asks for. Content changes come as close-after-write, so
// a file being written arrives once, when it is finished.
const (
	Create     = unix.IN_CREATE
	Delete     = unix.IN_DELETE
	Written    = unix.IN_CLOSE_WRITE
	MovedFrom  = unix.IN_MOVED_FROM
	MovedTo    = unix.IN_MOVED_TO
	DeleteSelf = unix.IN_DELETE_SELF
	MoveSelf   = unix.IN_MOVE_SELF
	Attrib     = unix.IN_ATTRIB
	IsDir      = unix.IN_ISDIR
	Overflow   = unix.IN_Q_OVERFLOW
	Ignored    = unix.IN_IGNORED
	Unmount    = unix.IN_UNMOUNT

	Mask = Create | Delete | Written | MovedFrom | MovedTo | DeleteSelf | MoveSelf
)

// Inotify is one inotify instance. Events are read with poll, so the
// descriptor may stay in blocking mode when it is passed to a NAS worker.
type Inotify struct {
	fd   int
	file *os.File
	// wake[1] is written to stop Run.
	wake [2]int

	once sync.Once
}

func New() (*Inotify, error) {
	fd, err := unix.InotifyInit1(unix.IN_CLOEXEC)
	if err != nil {
		if errors.Is(err, unix.EMFILE) {
			return nil, ErrLimit
		}
		return nil, fmt.Errorf("inotify: %w", err)
	}
	var wake [2]int
	if err := unix.Pipe2(wake[:], unix.O_CLOEXEC); err != nil {
		_ = unix.Close(fd)
		return nil, err
	}
	// The file is a second descriptor, handed to AddWatch and to NAS workers.
	dup, err := unix.FcntlInt(uintptr(fd), unix.F_DUPFD_CLOEXEC, 0)
	if err != nil {
		_ = unix.Close(fd)
		_ = unix.Close(wake[0])
		_ = unix.Close(wake[1])
		return nil, err
	}
	return &Inotify{fd: fd, file: os.NewFile(uintptr(dup), "inotify"), wake: wake}, nil
}

// File is the instance to pass to filesystem.Watching.AddWatch.
func (n *Inotify) File() *os.File { return n.file }

// Remove drops a watch. A watch whose folder is gone is already removed.
func (n *Inotify) Remove(wd int) {
	_, _ = unix.InotifyRmWatch(n.fd, uint32(wd))
}

// IsLimit reports whether err from adding a watch means the system limit.
func IsLimit(err error) bool {
	return errors.Is(err, unix.ENOSPC)
}

// Run hands batches of events to handle until Close.
func (n *Inotify) Run(handle func([]Event)) error {
	buf := make([]byte, 64<<10)
	fds := []unix.PollFd{{Fd: int32(n.fd), Events: unix.POLLIN}, {Fd: int32(n.wake[0]), Events: unix.POLLIN}}
	for {
		fds[0].Revents, fds[1].Revents = 0, 0
		if _, err := unix.Poll(fds, -1); err != nil {
			if errors.Is(err, unix.EINTR) {
				continue
			}
			return err
		}
		if fds[1].Revents != 0 {
			return nil
		}
		if fds[0].Revents&unix.POLLIN == 0 {
			continue
		}
		read, err := unix.Read(n.fd, buf)
		if err != nil {
			if errors.Is(err, unix.EINTR) || errors.Is(err, unix.EAGAIN) {
				continue
			}
			return err
		}
		handle(parse(buf[:read]))
	}
}

func parse(buf []byte) []Event {
	var events []Event
	for offset := 0; offset+unix.SizeofInotifyEvent <= len(buf); {
		raw := (*unix.InotifyEvent)(unsafe.Pointer(&buf[offset]))
		end := offset + unix.SizeofInotifyEvent + int(raw.Len)
		if end > len(buf) {
			break
		}
		name := buf[offset+unix.SizeofInotifyEvent : end]
		if i := bytes.IndexByte(name, 0); i >= 0 {
			name = name[:i]
		}
		events = append(events, Event{Watch: int(raw.Wd), Mask: raw.Mask, Cookie: raw.Cookie, Name: string(name)})
		offset = end
	}
	return events
}

// Close stops Run and releases the instance and every watch on it.
func (n *Inotify) Close() error {
	n.once.Do(func() {
		_, _ = unix.Write(n.wake[1], []byte{0})
	})
	return nil
}

// Release frees the descriptors once Run has returned.
func (n *Inotify) Release() {
	_ = n.file.Close()
	_ = unix.Close(n.fd)
	_ = unix.Close(n.wake[0])
	_ = unix.Close(n.wake[1])
}
