// Runs the official @modelcontextprotocol/conformance suite (MCP 2026-07-28) against the
// compiled `dozenal` binary over Streamable HTTP.
//
// Each scenario runs against a fresh localhost server on an ephemeral port. Non-applicable checks
// (diagnostic-only mock tools or capabilities dozenal intentionally omits) are listed explicitly:
// any unlisted failure fails the run, and any listed check that starts passing also fails so the
// list stays exact.
//
// usage: node scripts/conformance.mjs [--bin PATH]
// exit:  0 ok, 1 a conformance check failed, 2 usage
import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';

const PACKAGE = '@modelcontextprotocol/conformance@0.2.0';
const SPEC_VERSION = '2026-07-28';

// Official scenarios applicable to a tools-only 2026-07-28 server (`stdio`, `http`, `tools`).
// Every key under `expectedNonApplicable` must have a documented reason and must still fail;
// unexpected failures or stale entries fail the suite.
const SCENARIOS = [
  {
    name: 'tools-list',
    expectedNonApplicable: {},
  },
  {
    name: 'dns-rebinding-protection',
    expectedNonApplicable: {},
  },
  {
    name: 'http-header-validation',
    expectedNonApplicable: {},
  },
  {
    name: 'server-stateless',
    expectedNonApplicable: {
      'sep-2575-server-rejects-undeclared-capability':
        'requires diagnostic mock tool test_missing_capability',
      'sep-2575-missing-capability-http-400':
        'requires diagnostic mock tool test_missing_capability',
      'sep-2575-http-server-no-independent-requests-on-stream':
        'requires diagnostic mock tool test_streaming_elicitation',
      'sep-2575-server-no-log-without-loglevel':
        'requires diagnostic mock tool test_logging_tool',
    },
  },
  {
    name: 'caching',
    expectedNonApplicable: {
      'sep-2549-prompts-list-caching-hints': 'prompts capability is intentionally not enabled',
      'sep-2549-resources-list-caching-hints': 'resources capability is intentionally not enabled',
      'sep-2549-resources-templates-list-caching-hints':
        'resources capability is intentionally not enabled',
    },
  },
];

function parseArgs(argv) {
  let bin = null;
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === '--bin' && argv[i + 1]) {
      bin = resolve(argv[i + 1]);
      i += 1;
    } else {
      console.error(`Error: unknown argument '${argv[i]}'\n  Usage: node scripts/conformance.mjs [--bin PATH]`);
      process.exit(2);
    }
  }
  return { bin: bin ?? resolve('target/debug/dozenal') };
}

async function startServer(bin) {
  if (!existsSync(bin)) {
    console.error(`Error: binary not found at ${bin}\n  Fix: run 'cargo build -p dozenal' first`);
    process.exit(1);
  }
  const child = spawn(bin, ['http', '--listen', '127.0.0.1:0'], {
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  const rl = createInterface({ input: child.stderr });
  const port = await new Promise((resolvePort, rejectPort) => {
    const failStart = (err) => {
      clearTimeout(timer);
      rl.close();
      child.kill('SIGTERM');
      rejectPort(err);
    };
    const timer = setTimeout(
      () => failStart(new Error('timed out waiting for http_listening')),
      15_000,
    );
    child.once('exit', (code) => {
      failStart(new Error(`dozenal exited before listening (code ${code})`));
    });
    rl.on('line', (line) => {
      try {
        const event = JSON.parse(line);
        if (event.event === 'http_listening' && typeof event.port === 'number') {
          clearTimeout(timer);
          resolvePort(event.port);
        }
      } catch {
        // Ignore non-JSON stderr lines if any.
      }
    });
  });
  return { child, rl, port };
}

function findChecksJson(outputDir) {
  const dirs = readdirSync(outputDir).sort();
  for (let i = dirs.length - 1; i >= 0; i -= 1) {
    const candidate = join(outputDir, dirs[i], 'checks.json');
    if (existsSync(candidate)) {
      try {
        return JSON.parse(readFileSync(candidate, 'utf8'));
      } catch {
        return null;
      }
    }
  }
  return null;
}

function runScenario(url, scenario, workDir) {
  const outDir = join(workDir, scenario.name);
  const run = spawnSync(
    'npx',
    [
      '--yes',
      PACKAGE,
      'server',
      '--url',
      url,
      '--spec-version',
      SPEC_VERSION,
      '--scenario',
      scenario.name,
      '--output-dir',
      outDir,
    ],
    { encoding: 'utf8', timeout: 60_000 },
  );
  if (run.error) {
    return { ok: false, message: `failed to run ${PACKAGE}: ${run.error.message}` };
  }
  if (run.signal) {
    return { ok: false, message: `${PACKAGE} terminated by signal ${run.signal}` };
  }
  const checks = existsSync(outDir) ? findChecksJson(outDir) : null;
  if (!Array.isArray(checks) || checks.length === 0) {
    return {
      ok: false,
      message: `no checks.json produced (exit ${run.status})\n${run.stdout}\n${run.stderr}`,
    };
  }

  const expected = scenario.expectedNonApplicable;
  const expectedIds = new Set(Object.keys(expected));
  const failedIds = new Set();
  const unexpectedFailures = [];
  let passed = 0;
  let skipped = 0;

  for (const check of checks) {
    if (check.status === 'SUCCESS') {
      passed += 1;
    } else if (check.status === 'SKIPPED') {
      skipped += 1;
    } else if (check.status === 'FAILURE') {
      failedIds.add(check.id);
      if (!expectedIds.has(check.id)) {
        unexpectedFailures.push(`${check.id}: ${check.errorMessage ?? check.description}`);
      }
    } else {
      unexpectedFailures.push(`${check.id}: unexpected status '${check.status}'`);
    }
  }

  const staleExpected = [...expectedIds].filter((id) => !failedIds.has(id));
  if (expectedIds.size === 0 && run.status !== 0) {
    unexpectedFailures.push(`CLI exited with status ${run.status}`);
  }
  if (unexpectedFailures.length > 0 || staleExpected.length > 0) {
    const parts = [];
    if (unexpectedFailures.length > 0) {
      parts.push(`unexpected failures:\n  - ${unexpectedFailures.join('\n  - ')}`);
    }
    if (staleExpected.length > 0) {
      parts.push(
        `expected non-applicable checks no longer failing (remove from allowlist):\n  - ${staleExpected.join('\n  - ')}`,
      );
    }
    return { ok: false, message: parts.join('\n') };
  }

  const nonApplicable = failedIds.size;
  return {
    ok: true,
    summary: `passed ${passed}, skipped ${skipped}, expected non-applicable ${nonApplicable}`,
  };
}

async function main() {
  const { bin } = parseArgs(process.argv.slice(2));
  const workDir = mkdtempSync(join(tmpdir(), 'dozenal-conformance-'));
  const { child, rl, port } = await startServer(bin);
  const url = `http://127.0.0.1:${port}/mcp`;
  let failures = 0;

  try {
    console.log(`Running ${PACKAGE} (${SPEC_VERSION}) against ${url}`);
    for (const scenario of SCENARIOS) {
      const result = runScenario(url, scenario, workDir);
      if (result.ok) {
        console.log(`ok: ${scenario.name} (${result.summary})`);
      } else {
        failures += 1;
        console.error(`FAIL: ${scenario.name}\n${result.message}`);
      }
    }
  } finally {
    rl.close();
    child.kill('SIGTERM');
    rmSync(workDir, { recursive: true, force: true });
  }

  if (failures > 0) {
    process.exitCode = 1;
  }
}

main().catch((error) => {
  console.error(`Error: ${error.message}`);
  process.exitCode = 1;
});
