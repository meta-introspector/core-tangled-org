// Loads the repo's shared Tailwind config so status compiles `input.css` with
// the exact same theme/plugins as appview and docs. The build runs from the
// repo root (see `build:css` in package.json), and the plugins are resolved
// from this package's `node_modules` via NODE_PATH, so the shared config's
// `require(...)` calls work without a root node_modules.
const path = require('path');

module.exports = require(path.resolve(__dirname, '..', 'tailwind.config.js'));