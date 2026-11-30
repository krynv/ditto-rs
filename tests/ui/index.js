// `node --test tests/ui/` names this folder, and Node (since version 21) no longer looks inside a
// folder for tests: it loads the folder as one module, which is this file. So this file runs
// every *.test.mjs beside it. Naming the files works too: node --test "tests/ui/*.test.mjs".
'use strict';

const fs = require('node:fs');
const path = require('node:path');
const { pathToFileURL } = require('node:url');

// An older Node that does look inside the folder finds the test files by itself, and this file
// among them: then there is nothing to do here.
const entry = process.argv[1] ? path.resolve(process.argv[1]) : '';
const asFolder = entry === __dirname || (fs.existsSync(entry) && fs.statSync(entry).isDirectory());

if (asFolder) {
  (async () => {
    for (const name of fs.readdirSync(__dirname).filter((n) => n.endsWith('.test.mjs')).sort()) {
      await import(pathToFileURL(path.join(__dirname, name)).href);
    }
  })().catch((e) => {
    console.error(e);
    process.exitCode = 1;
  });
}
