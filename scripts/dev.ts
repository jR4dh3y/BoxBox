#!/usr/bin/env bun
/**
 * Development script for running frontend and backend concurrently
 * with colored output prefixes.
 *
 * Usage: bun run dev
 */

import { spawn, type Subprocess } from "bun";

// ANSI color codes
const colors = {
  reset: "\x1b[0m",
  cyan: "\x1b[36m",
  yellow: "\x1b[33m",
  red: "\x1b[31m",
  dim: "\x1b[2m",
  bold: "\x1b[1m",
};

const prefixes = {
  frontend: `${colors.cyan}[FE]${colors.reset}`,
  backend: `${colors.yellow}[BE]${colors.reset}`,
};

// Track child processes for cleanup
const processes: Subprocess[] = [];

/**
 * Prefix each line of output with a colored label
 */
function prefixStream(
  stream: ReadableStream<Uint8Array>,
  prefix: string
): void {
  const reader = stream.getReader();
  const decoder = new TextDecoder();
  let buffer = "";

  const processChunk = async () => {
    try {
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;

        buffer += decoder.decode(value, { stream: true });
        const lines = buffer.split("\n");
        buffer = lines.pop() || "";

        for (const line of lines) {
          if (line.trim()) {
            console.log(`${prefix} ${line}`);
          }
        }
      }

      // Flush remaining buffer
      if (buffer.trim()) {
        console.log(`${prefix} ${buffer}`);
      }
    } catch {
      // Stream closed
    }
  };

  processChunk();
}

/**
 * Spawn a process with prefixed output
 */
function spawnWithPrefix(
  name: keyof typeof prefixes,
  cmd: string[],
  cwd?: string,
  env: Record<string, string> = {}
): Subprocess {
  const prefix = prefixes[name];

  console.log(
    `${prefix} ${colors.dim}Starting: ${cmd.join(" ")}${colors.reset}`
  );

  const proc = spawn({
    cmd,
    cwd,
    stdout: "pipe",
    stderr: "pipe",
    env: {
      ...process.env,
      ...env,
      FORCE_COLOR: "1", // Enable colors in child processes
    },
  });

  if (proc.stdout) prefixStream(proc.stdout, prefix);
  if (proc.stderr) prefixStream(proc.stderr, `${prefix} ${colors.red}`);

  processes.push(proc);

  proc.exited.then((code) => {
    if (code !== 0 && code !== null) {
      console.log(
        `${prefix} ${colors.red}Process exited with code ${code}${colors.reset}`
      );
    }
  });

  return proc;
}

/**
 * Graceful shutdown handler
 */
async function shutdown(signal: string): Promise<void> {
  console.log(
    `\n${colors.dim}Received ${signal}, shutting down...${colors.reset}`
  );

  for (const proc of processes) {
    try {
      proc.kill("SIGTERM");
    } catch {
      // Process may already be dead
    }
  }

  // Wait a bit for graceful shutdown
  await Bun.sleep(500);

  // Force kill any remaining processes
  for (const proc of processes) {
    try {
      proc.kill("SIGKILL");
    } catch {
      // Process may already be dead
    }
  }

  process.exit(0);
}

// Register signal handlers
process.on("SIGINT", () => shutdown("SIGINT"));
process.on("SIGTERM", () => shutdown("SIGTERM"));

// Main entry point
async function main(): Promise<void> {
  console.log(`
${colors.bold}${colors.cyan}BoxBox - Development Mode${colors.reset}
${colors.dim}━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━${colors.reset}
`);

  const backendPort = process.env.BOXBOX_PORT || "8080";
  const backendUrl =
    process.env.BOXBOX_BACKEND_URL || `http://127.0.0.1:${backendPort}`;
  const frontendCmd = process.env.BOXBOX_FRONTEND_PORT
    ? ["bun", "run", "dev", "--", "--port", process.env.BOXBOX_FRONTEND_PORT]
    : ["bun", "run", "dev"];

  // Start frontend (Vite dev server with /api and /health proxy)
  spawnWithPrefix("frontend", frontendCmd, "./frontend", {
    BOXBOX_BACKEND_URL: backendUrl,
  });

  // Start backend with air hot reload when installed, or fall back to go run
  const goRun = [
    "go",
    "run",
    "./cmd/server",
    "--dev",
    "-config",
    "config.dev.yaml",
  ];
  if (Bun.which("air")) {
    spawnWithPrefix("backend", ["air", "-c", ".air.toml"], "./backend");
  } else {
    console.log(
      `${prefixes.backend} ${colors.dim}'air' not found; using go run (install air for Go hot reload)${colors.reset}`
    );
    spawnWithPrefix("backend", goRun, "./backend");
  }

  // Keep the process alive
  await new Promise(() => {});
}

main().catch((err) => {
  console.error(`${colors.red}Fatal error:${colors.reset}`, err);
  process.exit(1);
});
