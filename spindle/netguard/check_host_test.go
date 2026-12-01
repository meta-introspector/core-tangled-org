package netguard

import (
	"context"
	"testing"
)

func TestCheckHostRefusesSpecialAddresses(t *testing.T) {
	for _, host := range []string{
		"127.0.0.1", "127.0.0.1:8443", "10.1.2.3", "[::1]:443",
		"192.0.0.192:443", "[100::1]:443", "localhost",
	} {
		if err := CheckHost(context.Background(), host); err == nil {
			t.Errorf("CheckHost(%q) passed", host)
		}
	}
	for _, host := range []string{"8.8.8.8", "8.8.8.8:443"} {
		if err := CheckHost(context.Background(), host); err != nil {
			t.Errorf("CheckHost(%q) = %v", host, err)
		}
	}
}
