// Builds and tests the program with no feature, with each one alone, and with all of them. For each,
// checks that the program holds only the crates it should, and that a feature that is off does not
// answer. The list of features comes from Cargo, so there is none to keep up to date.
//
// usage: node scripts/features.mjs [--ends]
//        --ends  only the two ends: no feature, and all of them
// exit:  0 ok, 1 a check failed
import { execFileSync, spawnSync } from 'node:child_process';
import { join } from 'node:path';

const cargo = (...args) => execFileSync('cargo', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'], maxBuffer: 1 << 28 });
const metadata = JSON.parse(cargo('metadata', '--format-version', '1', '--no-deps'));
// The program is the crate that `cargo run` starts. The server is the crate of the template that it calls, and
// that holds the tests of the features.
const program = metadata.packages.find((p) => metadata.workspace_default_members.includes(p.id) && p.targets.some((t) => t.kind.includes('bin')));
const binary = program.targets.find((t) => t.kind.includes('bin')).name;
const own = new Set(metadata.packages.map((p) => p.name));
const needed = (crate) => crate.dependencies.filter((d) => own.has(d.name) && !d.optional && d.kind === null).map((d) => d.name);
const server = metadata.packages.find((p) => p.name.endsWith('-server') && needed(program).includes(p.name));
const always = [...needed(program), ...needed(server)];
// The crates for the developer's own tools and events may use other crates here, such as the one that asks the user.
const custom = metadata.packages.filter((p) => /-custom(-events)?$/.test(p.name) && program.dependencies.some((d) => d.name === p.name));
const used = needed;
const features = Object.keys(program.features).filter((f) => f !== 'default');
const transports = features.filter((f) => ['stdio', 'http'].includes(f));

// The methods of each feature that has some. The first one needs no arguments.
const methods = Object.entries({
  tools: ['tools/list'],
  resources: ['resources/list'],
  prompts: ['prompts/list'],
  skills: ['skills/list'],
  events: ['events/list', 'events/poll', 'events/stream', 'events/subscribe', 'events/unsubscribe'],
}).flatMap(([feature, all]) => all.map((method, at) => ({ feature, method, isFirst: at === 0 })));

// Every feature that these turn on, and each crate that they need as `dep:NAME`. A feature of the program
// passes itself on to the server as `SERVER/NAME`.
function needs(names, found = new Set(), crate = program) {
  for (const name of names) {
    const [, feature] = name.split('/');
    if (feature) {
      needs([feature], found, server);
      continue;
    }
    const key = crate === server && !name.startsWith('dep:') ? `${server.name}/${name}` : name;
    if (found.has(key)) continue;
    found.add(key);
    needs(crate.features[name] ?? [], found, crate);
  }
  return found;
}

// The crates that read archives.
const ARCHIVES = ['flate2', 'miniz_oxide', 'tar'];

let failed = 0;
function check(ok, set, what) {
  if (ok) return;
  failed += 1;
  console.error(`failed: with ${set}: ${what}`);
}

function talk(name) {
  const _meta = {
    'io.modelcontextprotocol/protocolVersion': '2026-07-28',
    'io.modelcontextprotocol/clientInfo': { name: 'features', version: '1' },
    'io.modelcontextprotocol/clientCapabilities': {},
  };
  const input = methods.map(({ method }, id) => JSON.stringify({ jsonrpc: '2.0', id, method, params: { _meta } }));
  const run = spawnSync(join(metadata.target_directory, 'debug', binary), [name], { input: `${input.join('\n')}\n`, encoding: 'utf8', timeout: 20000 });
  return run.stdout.trim().split('\n').filter(Boolean).map((line) => JSON.parse(line));
}

const ends = process.argv.slice(2).includes('--ends');
for (const chosen of [[], ...(ends ? [] : features.map((f) => [f])), features]) {
  const set = chosen.length === 0 ? 'no features' : chosen.length === 1 ? chosen[0] : 'all features';
  // The feature goes to the program, which passes it on. Naming the server too runs its tests with the same features.
  const args = ['-p', program.name, '--no-default-features', '--features', chosen.map((name) => `${program.name}/${name}`).join(',')];
  const both = [...args, '-p', server.name];
  const on = needs(chosen);

  const lint = spawnSync('cargo', ['clippy', '-q', ...both, '--all-targets', '--', '-D', 'warnings'], { encoding: 'utf8' });
  check(lint.status === 0, set, `clippy\n${lint.stderr}`);
  const test = spawnSync('cargo', ['test', '-q', ...both], { encoding: 'utf8' });
  check(test.status === 0, set, `tests\n${test.stdout}${test.stderr}`);

  const expected = new Set([program.name, ...always, ...[...on].filter((n) => n.startsWith('dep:')).map((n) => n.slice(4))]);
  // Twice, because the tools may use the events.
  for (const crate of [...custom, ...custom]) if (expected.has(crate.name)) used(crate).forEach((name) => expected.add(name));
  const tree = cargo('tree', ...args, '-e', 'normal', '--prefix', 'none', '--format', '{p}');
  const held = new Set(tree.split('\n').map((line) => line.split(' ')[0]).filter((name) => own.has(name)));
  for (const name of held.difference(expected)) check(false, set, `the program holds ${name}`);
  for (const name of expected.difference(held)) check(false, set, `the program lacks ${name}`);
  // Only the feature for OCI artifacts may bring code that reads archives. A project without that feature
  // decides for itself what it holds.
  const all = new Set(tree.split('\n').map((line) => line.split(' ')[0]));
  if (features.includes('content-oci') && !on.has('content-oci')) for (const name of ARCHIVES) check(!all.has(name), set, `the program holds ${name}, which reads archives`);

  if (test.status !== 0) continue;
  if (chosen.some((name) => transports.includes(name)) && on.has('stdio')) {
    const answers = talk('stdio');
    methods.forEach(({ feature, method, isFirst }, id) => {
      if (on.has(feature) && !isFirst) return;
      const answer = answers.find((a) => a.id === id);
      const good = on.has(feature) ? answer?.result : answer?.error?.code === -32601;
      check(good, set, `${method} answered ${JSON.stringify(answer)}`);
    });
  } else if (!transports.some((name) => on.has(name))) {
    const run = spawnSync(join(metadata.target_directory, 'debug', binary), [], { encoding: 'utf8', timeout: 20000 });
    check(run.status === 70 && run.stderr.includes('no-transport'), set, 'a program with no transport does not say so');
  }
  console.log(`tested: ${set}`);
}
process.exitCode = failed > 0 ? 1 : 0;
