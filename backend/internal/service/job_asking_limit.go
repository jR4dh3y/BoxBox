package service

import (
	"slices"
	"sync"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

// An asking job can hold its folder tree while it waits for an answer, so
// only this many run or wait at once. The rest stay pending until one ends,
// so a paste of many items still asks about each of them.
const (
	askingJobsPerOwner = 16
	askingJobsInAll    = 64
)

// askingLimit counts the asking jobs that run or wait, per owner and in all,
// and keeps the jobs past a cap, in order, until one ends.
type askingLimit struct {
	mu              sync.Mutex
	perOwner, inAll int
	active          map[string]int
	total           int
	deferred        []*model.Job
	// Reserve before publishing, across both the work queue and deferred jobs.
	pending chan struct{}
	// freed wakes dispatch when an asking job ends.
	freed chan struct{}
}

func newAskingLimit(perOwner, inAll int) *askingLimit {
	return &askingLimit{pending: make(chan struct{}, config.JobQueueSize), perOwner: perOwner, inAll: inAll, active: map[string]int{}, freed: make(chan struct{}, 1)}
}

func (l *askingLimit) fits(owner string) bool {
	return l.active[owner] < l.perOwner && l.total < l.inAll
}

func (l *askingLimit) take(owner string) {
	<-l.pending
	l.active[owner]++
	l.total++
}

// admit counts job as active, or keeps it for later and returns false.
func (l *askingLimit) admit(job *model.Job) bool {
	l.mu.Lock()
	defer l.mu.Unlock()
	if !l.fits(job.Owner) {
		l.deferred = append(l.deferred, job)
		return false
	}
	l.take(job.Owner)
	return true
}

// next admits and returns the oldest kept job that fits now, or nil. It drops
// kept jobs that gone reports, such as cancelled ones.
func (l *askingLimit) next(gone func(*model.Job) bool) *model.Job {
	l.mu.Lock()
	defer l.mu.Unlock()
	for i := 0; i < len(l.deferred); i++ {
		job := l.deferred[i]
		if gone(job) {
			<-l.pending
			l.deferred = slices.Delete(l.deferred, i, i+1)
			i--
			continue
		}
		if l.fits(job.Owner) {
			l.deferred = slices.Delete(l.deferred, i, i+1)
			l.take(job.Owner)
			return job
		}
	}
	return nil
}

// release ends an admitted job and wakes dispatch.
func (l *askingLimit) release(owner string) {
	l.mu.Lock()
	l.active[owner]--
	if l.active[owner] == 0 {
		delete(l.active, owner)
	}
	l.total--
	l.mu.Unlock()
	l.wake()
}

func (l *askingLimit) wake() {
	select {
	case l.freed <- struct{}{}:
	default:
	}
}
