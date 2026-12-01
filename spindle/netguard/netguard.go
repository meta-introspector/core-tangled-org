// refuses outbound dials to special-purpose addresses, for anywhere
// spindle fetches user-influenced urls (workflow caches, PDS blob
// fetches)
package netguard

import (
	"context"
	"fmt"
	"net"
	"syscall"

	ranges "tangled.org/core/netguard"
)

var BlockedRoutes = ranges.BlockedRoutes()

var BlockedNets = func() []*net.IPNet {
	nets := make([]*net.IPNet, 0, len(BlockedRoutes))
	for _, route := range BlockedRoutes {
		_, ipnet, err := net.ParseCIDR(route)
		if err != nil {
			panic(fmt.Sprintf("parse blocked route %q: %v", route, err))
		}
		nets = append(nets, ipnet)
	}
	return nets
}()

// net.Dialer Control func rejecting blocked special-purpose addresses.
// this should run after dns resolution, so it should cover any rebinding tricks
func RefuseSpecialPurposeAddrs(network, address string, _ syscall.RawConn) error {
	host, _, err := net.SplitHostPort(address)
	if err != nil {
		return fmt.Errorf("split dial address %q: %w", address, err)
	}
	ip := net.ParseIP(host)
	if ip == nil {
		return fmt.Errorf("refusing to dial non-IP address %q", host)
	}
	bits := 128
	if ip4 := ip.To4(); ip4 != nil {
		ip = ip4
		bits = 32
	}
	for _, ipnet := range BlockedNets {
		_, blockedBits := ipnet.Mask.Size()
		if blockedBits != bits {
			continue
		}
		if ipnet.Contains(ip) {
			return fmt.Errorf("refusing to dial %s: %s is blocked", ip, ipnet)
		}
	}
	return nil
}

// for callers that hand a host to a program that dials on its own, like git
func CheckHost(ctx context.Context, hostport string) error {
	host, _, err := net.SplitHostPort(hostport)
	if err != nil {
		host = hostport
	}
	ips, err := net.DefaultResolver.LookupIPAddr(ctx, host)
	if err != nil {
		return fmt.Errorf("resolving %s: %w", host, err)
	}
	for _, ip := range ips {
		if err := RefuseSpecialPurposeAddrs("tcp", net.JoinHostPort(ip.IP.String(), "0"), nil); err != nil {
			return fmt.Errorf("%s: %w", host, err)
		}
	}
	return nil
}
