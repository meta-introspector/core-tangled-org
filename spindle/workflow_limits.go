package spindle

import "errors"

// every workflow file costs a goroutine, a log file and some status rows
const maxWorkflowFiles = 32

var errTooManyWorkflowFiles = errors.New("too many workflow files")
