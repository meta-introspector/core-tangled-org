// This go.mod prevents go from trying to zip this directory into the
// tangled.org/core module. Go module zips reject file paths containing ':',
// and the fixture paths here are named after DIDs (did:plc:...), so without
// this file `go get tangled.org/core@<version>` fails with
// "malformed file path ... invalid char ':'".
//
// Go leaves out any subdirectory that has its own go.mod, whatever the file
// contains, so this file needs no module directive. Nothing here is Go code;
// localinfra/scripts reads these fixtures straight from disk.
