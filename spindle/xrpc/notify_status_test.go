package xrpc

import (
	"errors"
	"fmt"
	"net/http"
	"testing"
)

type statusCarrier struct{ status int }

func (e statusCarrier) Error() string   { return "carries a status" }
func (e statusCarrier) HTTPStatus() int { return e.status }

func TestNotifyEventAnswersWithTheStatusAnErrorCarries(t *testing.T) {
	for name, tc := range map[string]struct {
		err    error
		status int
	}{
		"an error carrying a status": {fmt.Errorf("handling the push: %w", statusCarrier{http.StatusUnprocessableEntity}), http.StatusUnprocessableEntity},
		"an error without a status":  {errors.New("boom"), http.StatusInternalServerError},
	} {
		t.Run(name, func(t *testing.T) {
			f := newNotifyFixture(t)
			f.ev.err = tc.err
			w := f.post(t, f.goodToken(t), pushBody(notifyRepo))
			if w.Code != tc.status {
				t.Fatalf("status = %d, want %d: %s", w.Code, tc.status, w.Body.String())
			}
		})
	}
}
