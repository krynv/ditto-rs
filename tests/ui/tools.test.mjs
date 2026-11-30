// The two translation tools are written in Python (tools/i18n_extract.py, tools/i18n_convert.py)
// and have their own tests in tests/tools/. They are run from here, so that one command checks
// everything, and so is the check that tools/i18n/strings.json still says what the sources say.
//
//   node --test tests/ui/
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));

/** The command that starts Python 3 here, or null: "python3", "python", or the Windows launcher. */
function findPython() {
  for (const command of [['python3'], ['python'], ['py', '-3']]) {
    const probe = spawnSync(command[0], [...command.slice(1), '-c', 'import sys; print(sys.version_info[0], sys.version_info[1])'], { encoding: 'utf8' });
    if (probe.status !== 0 || !probe.stdout) continue;
    const [major, minor] = probe.stdout.trim().split(' ').map(Number);
    if (major === 3 && minor >= 8) return command;
  }
  return null;
}

const python = findPython();
// -I: nothing but the standard library is on the path, as the tools promise. -B: no __pycache__.
const run = (args) => spawnSync(python[0], [...python.slice(1), '-I', '-B', ...args], { cwd: root, encoding: 'utf8', timeout: 120000 });
const skip = python ? false : 'Python 3 is not installed here (the tools in tools/ need it)';

test('the tests of the translation tools pass (tests/tools)', { skip }, () => {
  const result = run(['-m', 'unittest', 'discover', '-s', 'tests/tools', '-t', 'tests/tools']);
  assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`);
  const ran = /Ran (\d+) tests/.exec(result.stderr);
  assert.ok(ran && Number(ran[1]) >= 80, `fewer tests ran than there are:\n${result.stderr}`);
});

test('the list of strings is what the extractor finds in the sources now', { skip }, () => {
  // Once the labels are wrapped in t(...) the list is read from those calls, and then text in the
  // pages that nobody marked for translation is a fault too (--lint).
  const mode = JSON.parse(readFileSync(`${root}tools/i18n/strings.json`, 'utf8')).mode;
  const result = run(['tools/i18n_extract.py', '--check', ...(mode === 'calls' ? ['--lint'] : [])]);
  assert.equal(result.status, 0, `tools/i18n/strings.json is out of date, or the sources hold text that cannot be translated: run python3 -I tools/i18n_extract.py, then python3 -I tools/i18n_convert.py with the folder of Ditto's language files (or with --prune).\n${result.stdout}\n${result.stderr}`);
});
