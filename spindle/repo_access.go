package spindle

import "tangled.org/core/spindle/internal/repoaccess"

func (s *Spindle) repoAccess() *repoaccess.Access {
	s.accessOnce.Do(func() {
		if s.access == nil {
			s.access = repoaccess.NewLive(s.db, s.knots, &s.cfg.Server, s, nil)
		}
	})
	return s.access
}
