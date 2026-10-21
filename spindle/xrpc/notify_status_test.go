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
	f := newNotifyFixture(t)
	f.ev.err = fmt.Errorf("handling the push: %w", statusCarrier{http.StatusUnprocessableEntity})
	w := f.post(t, f.goodToken(t), pushBody(notifyRepo))
	if w.Code != http.StatusUnprocessableEntity {
		t.Fatalf("status = %d, want 422: %s", w.Code, w.Body.String())
	}
}

func TestNotifyEventAnswers500ForAnErrorWithoutAStatus(t *testing.T) {
	f := newNotifyFixture(t)
	f.ev.err = errors.New("boom")
	w := f.post(t, f.goodToken(t), pushBody(notifyRepo))
	if w.Code != http.StatusInternalServerError {
		t.Fatalf("status = %d, want 500: %s", w.Code, w.Body.String())
	}
}
