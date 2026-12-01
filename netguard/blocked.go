package netguard

import (
	_ "embed"
	"strings"
)

//go:embed blocked.txt
var blockedCIDRs string

func BlockedRoutes() []string {
	var routes []string
	for _, line := range strings.Split(blockedCIDRs, "\n") {
		value, _, _ := strings.Cut(line, "#")
		if route := strings.TrimSpace(value); route != "" {
			routes = append(routes, route)
		}
	}
	return routes
}
