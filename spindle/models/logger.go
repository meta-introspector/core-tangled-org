package models

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"unicode/utf8"
)

// a step that never prints a newline still has to reach the log, so a line
// goes out once this much is waiting. 64KiB keeps a log line readable in the ui
const maxLogLine = 64 << 10

type WorkflowLogger interface {
	Close() error
	DataWriter(idx int, stream string) io.Writer
	ControlWriter(idx int, step Step, stepStatus StepStatus) io.Writer
	EndWriter(idx int, step Step, outcome StepOutcome) io.Writer
}

type NullLogger struct{}

func (l NullLogger) Close() error                                { return nil }
func (l NullLogger) DataWriter(idx int, stream string) io.Writer { return io.Discard }
func (l NullLogger) ControlWriter(idx int, step Step, stepStatus StepStatus) io.Writer {
	return io.Discard
}
func (l NullLogger) EndWriter(idx int, step Step, outcome StepOutcome) io.Writer {
	return io.Discard
}

type FileWorkflowLogger struct {
	file         *os.File
	encoder      *json.Encoder
	mask         *SecretMask
	secretValues []string
	dataWriters  []*dataWriter
}

func NewFileWorkflowLogger(baseDir string, wid WorkflowId, secretValues []string) (WorkflowLogger, error) {
	path := LogFilePath(baseDir, wid)
	file, err := os.OpenFile(path, os.O_CREATE|os.O_WRONLY|os.O_APPEND, 0644)
	if err != nil {
		return nil, fmt.Errorf("creating log file: %w", err)
	}
	return &FileWorkflowLogger{
		file:         file,
		encoder:      json.NewEncoder(file),
		mask:         NewSecretMask(secretValues),
		secretValues: append([]string(nil), secretValues...),
	}, nil
}

// AddSecretValues registers values that only became known after the log was
// opened, e.g. a credential minted once the workflow held its slot. Call it
// before the first write so nothing reaches the file unmasked.
func (l *FileWorkflowLogger) AddSecretValues(values ...string) {
	l.secretValues = append(l.secretValues, values...)
	l.mask = NewSecretMask(l.secretValues)
}

func LogFilePath(baseDir string, workflowID WorkflowId) string {
	logFilePath := filepath.Join(baseDir, fmt.Sprintf("%s.log", workflowID.String()))
	return logFilePath
}

func LegacyLogFilePath(baseDir, knot string, pipelineID PipelineId, workflow string) string {
	return filepath.Join(baseDir, fmt.Sprintf("%s-%s-%s.log", normalize(knot), pipelineID, normalize(workflow)))
}

func (l *FileWorkflowLogger) Close() error {
	for _, w := range l.dataWriters {
		if err := w.flush(); err != nil {
			return err
		}
	}
	return l.file.Close()
}

func (l *FileWorkflowLogger) DataWriter(idx int, stream string) io.Writer {
	w := &dataWriter{
		logger: l,
		idx:    idx,
		stream: stream,
	}
	l.dataWriters = append(l.dataWriters, w)
	return w
}

func (l *FileWorkflowLogger) ControlWriter(idx int, step Step, stepStatus StepStatus) io.Writer {
	return &controlWriter{
		logger:     l,
		idx:        idx,
		step:       step,
		stepStatus: stepStatus,
	}
}

func (l *FileWorkflowLogger) EndWriter(idx int, step Step, outcome StepOutcome) io.Writer {
	return &controlWriter{
		logger:     l,
		idx:        idx,
		step:       step,
		stepStatus: StepStatusEnd,
		outcome:    outcome,
	}
}

type dataWriter struct {
	logger *FileWorkflowLogger
	idx    int
	stream string
	// trailing bytes held back so a secret split across writes still
	// matches, flushed on Close or once enough data arrives
	pending []byte
	// leading bytes of pending already known to hold no newline, so a write
	// only scans what it added
	scanned int
}

func (w *dataWriter) Write(p []byte) (int, error) {
	w.pending = append(w.pending, p...)
	if err := w.flushCompleteLines(); err != nil {
		return 0, err
	}
	return len(p), nil
}

func (w *dataWriter) flushCompleteLines() error {
	limit := len(w.pending) - w.logger.mask.Window()
	if limit <= 0 {
		return nil
	}

	for {
		i := bytes.IndexByte(w.pending[w.scanned:limit], '\n')
		if i < 0 {
			if limit < maxLogLine {
				w.scanned = limit
				return nil
			}
			return w.emitLongRun()
		}
		lineEnd := w.scanned + i + 1
		line := append([]byte(nil), w.pending[:lineEnd]...)
		w.pending = w.pending[lineEnd:]
		limit -= lineEnd
		w.scanned = 0
		if err := w.emit(line); err != nil {
			return err
		}
	}
}

// masks first and cuts after, because a cut in raw bytes can land inside a secret
// and let both halves through. the last window bytes of the masked text stay
// held, they are what a secret still arriving could start with
func (w *dataWriter) emitLongRun() error {
	masked := w.logger.mask.Mask(string(w.pending))
	cut := len(masked) - w.logger.mask.Window()
	for cut > 0 && cut < len(masked) && !utf8.RuneStart(masked[cut]) {
		cut--
	}
	w.scanned = 0
	if cut <= 0 {
		w.pending = []byte(masked)
		return nil
	}
	w.pending = []byte(masked[cut:])
	return w.emit([]byte(masked[:cut]))
}

// the writer is done, so a buffered tail can no longer grow into a full
// secret and goes out as-is
func (w *dataWriter) flush() error {
	if len(w.pending) == 0 {
		return nil
	}
	pending := w.pending
	w.pending = nil
	w.scanned = 0
	return w.emit(pending)
}

func (w *dataWriter) emit(p []byte) error {
	line := strings.TrimRight(string(p), "\r\n")
	if w.logger.mask != nil {
		line = w.logger.mask.Mask(line)
	}
	entry := NewDataLogLine(w.idx, line, w.stream)
	return w.logger.encoder.Encode(entry)
}

type controlWriter struct {
	logger     *FileWorkflowLogger
	idx        int
	step       Step
	stepStatus StepStatus
	outcome    StepOutcome
}

func (w *controlWriter) Write(_ []byte) (int, error) {
	entry := NewControlLogLine(w.idx, w.step, w.stepStatus)
	entry.StepOutcome = w.outcome
	if err := w.logger.encoder.Encode(entry); err != nil {
		return 0, err
	}
	return len(w.step.Name()), nil
}
