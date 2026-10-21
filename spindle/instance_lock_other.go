//go:build !unix

package spindle

func lockInstance(string) (func(), error) { return func() {}, nil }
