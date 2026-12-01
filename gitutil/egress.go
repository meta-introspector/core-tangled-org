package gitutil

import (
	"context"
	"sync"

	"tangled.org/core/netutil"
)

type guardedKey struct{}

var egressProxy = sync.OnceValues(func() (string, error) {
	return netutil.NewSafeConnectProxy(nil, nil, false).AnyPort().Start()
})

// Guarded makes git under the returned context reach the network only through a proxy
// that only dials public addresses, and follow no redirects. the proxy checks the address
// it really dials, which covers dns rebinding too
func Guarded(ctx context.Context) context.Context {
	return context.WithValue(ctx, guardedKey{}, true)
}

func egressConfig(ctx context.Context) []configEntry {
	if guarded, _ := ctx.Value(guardedKey{}).(bool); !guarded {
		return nil
	}
	addr, err := egressProxy()
	if err != nil {
		// nothing listens there and git fails closed
		addr = "127.0.0.1:0"
	}
	return []configEntry{
		{"http.proxy", "http://" + addr},
		{"http.followRedirects", "false"},
	}
}
