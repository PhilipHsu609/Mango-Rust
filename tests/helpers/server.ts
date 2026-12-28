import { execFile, spawn, type ChildProcess } from 'node:child_process';
import { once } from 'node:events';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';

const ROOT = fileURLToPath(new URL('../../', import.meta.url));
const BINARY = path.join(ROOT, 'target/debug/mango-rust');

export const ADMIN = { username: 'testuser', password: 'testpass123' };
export const READER = { username: 'testuser2', password: 'testpass123' };

export async function runCli(...args: string[]): Promise<string> {
  const { stdout } = await promisify(execFile)(BINARY, args, { cwd: ROOT, timeout: 15000 });
  return stdout;
}

export interface ServerOptions {
  /** Fills the library folder, which is empty otherwise. */
  library?: (directory: string) => Promise<void>;
  settings?: Record<string, string | number | boolean>;
  configArgs?: (configPath: string) => string[];
  env?: NodeJS.ProcessEnv;
}

export interface TestServer {
  url: string;
  configPath: string;
  libraryPath: string;
  /** Stop the process and start it again with the same data. */
  restart(): Promise<void>;
  close(): Promise<void>;
}

// Workers start in ranges of their own. These lie below the ports the system hands
// out to outgoing connections, which could take one before the server does.
let nextPort = 20000 + 100 * Number(process.env.TEST_PARALLEL_INDEX ?? 0);
async function availablePort(): Promise<number> {
  while (true) {
    const port = nextPort++;
    const listener = createServer().listen(port, '127.0.0.1');
    const free = await Promise.race([once(listener, 'listening').then(() => true), once(listener, 'error').then(() => false)])
      .catch(() => false);
    if (!free) continue;
    listener.close();
    await once(listener, 'close');
    return port;
  }
}

async function launch(args: string[], env: NodeJS.ProcessEnv, address: string): Promise<ChildProcess> {
  const child = spawn(BINARY, args, { cwd: ROOT, env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'pipe'] });
  let output = '';
  const capture = (chunk: Buffer) => { output = (output + chunk.toString()).slice(-16000); };
  child.stdout.on('data', capture);
  child.stderr.on('data', capture);
  // Its own output proves that this process has the port and has read the library.
  const ready = [`Server listening on ${address}`, 'Background library scan completed'];
  const deadline = Date.now() + 15000;
  while (!ready.every(line => output.includes(line))) {
    if (child.exitCode !== null || child.signalCode !== null) throw new Error(`The test server stopped during startup\n${output}`);
    if (Date.now() > deadline) {
      child.kill('SIGKILL');
      throw new Error(`The test server did not become ready\n${output}`);
    }
    await delay(20);
  }
  return child;
}

async function stop(child: ChildProcess): Promise<void> {
  if (child.exitCode !== null || child.signalCode !== null) return;
  const force = setTimeout(() => child.kill('SIGKILL'), 5000);
  child.kill('SIGTERM');
  await once(child, 'exit');
  clearTimeout(force);
}

/** Start a server with its own configuration, database, library and users. */
export async function startServer(options: ServerOptions = {}): Promise<TestServer> {
  const directory = await mkdtemp(path.join(tmpdir(), 'mango-test-server-'));
  try {
    const libraryPath = path.join(directory, 'library');
    await mkdir(libraryPath);
    await options.library?.(libraryPath);

    const port = await availablePort();
    const configPath = path.join(directory, 'config.yml');
    const settings = {
      host: '127.0.0.1',
      port,
      library_path: libraryPath,
      db_path: path.join(directory, 'mango.db'),
      queue_db_path: path.join(directory, 'queue.db'),
      library_cache_path: path.join(directory, 'cache.bin'),
      upload_path: path.join(directory, 'uploads'),
      plugin_path: path.join(directory, 'plugins'),
      scan_interval_minutes: 0,
      thumbnail_generation_interval_hours: 0,
      ...options.settings,
      log_level: 'info',
    };
    await writeFile(configPath, Object.entries(settings).map(([key, value]) => `${key}: ${JSON.stringify(value)}\n`).join(''));
    for (const [{ username, password }, role] of [[ADMIN, ['--admin']], [READER, []]] as const) {
      await runCli('--config', configPath, 'admin', 'user', 'add', '--username', username, '--password', password, ...role);
    }

    const start = () => launch(options.configArgs?.(configPath) ?? ['--config', configPath], options.env ?? {}, `127.0.0.1:${port}`);
    let child = await start();
    return {
      url: `http://127.0.0.1:${port}`,
      configPath,
      libraryPath,
      async restart() {
        await stop(child);
        child = await start();
      },
      async close() {
        await stop(child);
        await rm(directory, { recursive: true, force: true });
      },
    };
  } catch (error) {
    await rm(directory, { recursive: true, force: true });
    throw error;
  }
}
