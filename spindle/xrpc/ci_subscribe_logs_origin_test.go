package xrpc

import (
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/gorilla/websocket"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/xrpc/serviceauth"
)

func TestLogStreamFollowsTheCorsOrigins(t *testing.T) {
	const same = "same origin"
	for _, tc := range []struct {
		name    string
		origins []string
		origin  string
		upgrade bool
	}{
		{"cors off refuses another origin", nil, "https://web.example", false},
		{"cors off lets the same origin in", nil, same, true},
		{"any origin", []string{"*"}, "https://web.example", true},
		{"a listed origin", []string{"https://web.example"}, "https://web.example", true},
		{"a listed origin in other case", []string{"https://web.example"}, "HTTPS://WEB.EXAMPLE", true},
		{"an unlisted origin", []string{"https://web.example"}, "https://evil.example", false},
		{"no origin header", []string{"https://web.example"}, "", true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			x, id, repo := newOrgPipelineXrpc(t)
			x.Config = &config.Config{}
			x.Config.Server.LogDir = t.TempDir()
			x.Config.Server.CorsOrigins = tc.origins
			x.ServiceAuth = serviceauth.NewServiceAuth(slog.Default(), nil, "did:web:spindle.test")
			srv := httptest.NewServer(x.Router())
			t.Cleanup(srv.Close)

			header := http.Header{}
			switch tc.origin {
			case "":
			case same:
				header.Set("Origin", srv.URL)
			default:
				header.Set("Origin", tc.origin)
			}
			url := "ws" + strings.TrimPrefix(srv.URL, "http") + "/" + org_tangled.CiSubscribePipelineLogsNSID + "?repo=" + repo + "&pipeline=" + id.String()
			conn, resp, err := websocket.DefaultDialer.Dial(url, header)
			if err == nil {
				conn.Close()
			}
			if got := err == nil; got != tc.upgrade {
				status := 0
				if resp != nil {
					status = resp.StatusCode
				}
				t.Fatalf("upgraded = %v (status %d, %v), want %v", got, status, err, tc.upgrade)
			}
		})
	}
}
