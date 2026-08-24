package knotstream

import (
	"sync/atomic"

	"tangled.org/core/knotmirror/models"
)

type subscription struct {
	hostname string

	lastSeq    atomic.Int64
	appliedSeq atomic.Int64

	scheduler *ParallelScheduler
}

func (s *subscription) LastSeq() int64 {
	return s.lastSeq.Load()
}

func (s *subscription) AppliedSeq() int64 {
	return s.appliedSeq.Load()
}

func (s *subscription) MarkApplied(seq int64) {
	for {
		current := s.appliedSeq.Load()
		if seq <= current || s.appliedSeq.CompareAndSwap(current, seq) {
			return
		}
	}
}

func (s *subscription) HostCursor() models.HostCursor {
	return models.HostCursor{
		Hostname: s.hostname,
		LastSeq:  s.AppliedSeq(),
	}
}
