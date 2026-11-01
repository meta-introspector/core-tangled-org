package quota

import "fmt"

// users read this text as the workflow's error
type LimitDenial struct {
	Scope     Scope
	Resource  string
	Requested int64
	Limit     int64
}

func (d *LimitDenial) Error() string {
	resource, perWorkflow := WorkflowLimits[d.Resource]
	if !perWorkflow {
		resource = d.Resource
	}
	var who string
	switch {
	case perWorkflow && d.Scope == ScopeRepo:
		who = "workflows in this repository can"
	case perWorkflow:
		who = "workflows from this repository's owner can"
	case d.Scope == ScopeRepo:
		who = "this repository can"
	default:
		who = "this repository's owner can"
	}
	allowed := amount(resource, d.Limit)
	if !perWorkflow {
		allowed += " at once"
	}
	return fmt.Sprintf("this workflow asks for %s, but %s use at most %s", request(resource, d.Requested), who, allowed)
}

func (d *LimitDenial) Is(target error) bool { return target == ErrDenied }

func amount(resource string, n int64) string {
	switch resource {
	case ResourceVCPUs:
		if n == 1 {
			return "1 vCPU"
		}
		return fmt.Sprintf("%d vCPUs", n)
	case ResourceMemoryMiB, ResourceDiskMiB:
		if n%1024 == 0 {
			return fmt.Sprintf("%d GiB", n/1024)
		}
		return fmt.Sprintf("%d MiB", n)
	default:
		return fmt.Sprintf("%d %s", n, resource)
	}
}

func request(resource string, n int64) string {
	switch resource {
	case ResourceMemoryMiB:
		return amount(resource, n) + " of memory"
	case ResourceDiskMiB:
		return amount(resource, n) + " of disk"
	default:
		return amount(resource, n)
	}
}
