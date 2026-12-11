import { execFile, spawn } from "node:child_process";
import { constants as fsConst } from "node:fs";
import { access } from "node:fs/promises";
import path from "node:path";
import { promisify } from "node:util";
import { BoundParseError } from "./errors.js";
import type { Detection, DiagnosticEntry, ExtractOptions, Extraction } from "./types.js";

const execFileAsync = promisify(execFile);

export interface ClientConfig {
  binaryPath?: string;
  timeoutMs?: number;
}

async function resolveVerifiedBinary(explicit?: string): Promise<string> {
  const chosen = explicit ?? process.env.BOUNDPARSE_BINARY;
  if (!chosen) {
    throw new BoundParseError(
      "explicit binaryPath or BOUNDPARSE_BINARY env var is required; PATH lookup disabled",
    );
  }
  const absBin = path.resolve(chosen);
  await access(absBin, fsConst.X_OK).catch(() => {
    throw new BoundParseError(`boundparse binary not executable at '${absBin}'`);
  });

  const workerName = process.platform === "win32" ? "boundparse-worker.exe" : "boundparse-worker";
  const workerPath = path.join(path.dirname(absBin), workerName);
  await access(workerPath, fsConst.X_OK).catch(() => {
    throw new BoundParseError(`isolated worker '${workerName}' missing beside '${absBin}'`);
  });

  const { stdout } = await execFileAsync(absBin, ["--version"], { timeout: 5000 }).catch((e) => {
    throw new BoundParseError(`version verification failed: ${String(e)}`);
  });
  if (!stdout.includes("boundparse ") || !stdout.includes("schema=1.0")) {
    throw new BoundParseError(`unexpected binary version string at '${absBin}': ${stdout.trim()}`);
  }
  return absBin;
}

function buildExtractArgs(sourceArg: string, filenameHint: string | undefined, opts: ExtractOptions): string[] {
  const args: string[] = [];
  if (opts.configPath) {
    args.push("--config", opts.configPath);
  }
  args.push("extract", "--format", "json");
  if (filenameHint) {
    args.push("--filename", filenameHint);
  }
  const mode = (opts.mode ?? "best_effort").replace("_", "-");
  args.push("--policy", mode);
  args.push("--embedded", opts.recursive ? "recursive" : "off");
  if (opts.allowPartial ?? true) {
    args.push("--allow-partial");
  }
  if (opts.includeRawText) {
    args.push("--raw");
  }
  if (opts.ocr) {
    args.push("--ocr");
  }
  args.push("--", sourceArg);
  return args;
}

export class BoundParseClient {
  private readonly binaryPath: string;
  private readonly timeoutMs: number;

  private constructor(binaryPath: string, timeoutMs: number) {
    this.binaryPath = binaryPath;
    this.timeoutMs = timeoutMs;
  }

  static async create(config: ClientConfig = {}): Promise<BoundParseClient> {
    const bin = await resolveVerifiedBinary(config.binaryPath);
    return new BoundParseClient(bin, config.timeoutMs ?? 35_000);
  }

  async detectBytes(
    data: Uint8Array,
    filenameHint?: string,
  ): Promise<{ detection: Detection; diagnostics: DiagnosticEntry[] }> {
    const args = ["detect", "-", "--format", "json"];
    if (filenameHint) {
      args.push("--filename", filenameHint);
    }
    const { code, stdout, stderr } = await this.runSubprocess(args, data);
    if (code !== 0) {
      throw new BoundParseError(stderr.toString("utf8").trim() || `detect exited ${code}`, code);
    }
    return JSON.parse(stdout.toString("utf8")) as {
      detection: Detection;
      diagnostics: DiagnosticEntry[];
    };
  }

  async extractFile(filePath: string, options: ExtractOptions = {}): Promise<Extraction> {
    const abs = path.resolve(filePath);
    const args = buildExtractArgs(abs, path.basename(abs), options);
    return this.runExtract(args);
  }

  async extractBytes(
    data: Uint8Array,
    filenameHint?: string,
    options: ExtractOptions = {},
  ): Promise<Extraction> {
    const args = buildExtractArgs("-", filenameHint, options);
    return this.runExtract(args, data);
  }

  private async runExtract(args: string[], stdinBytes?: Uint8Array): Promise<Extraction> {
    const { code, stdout, stderr } = await this.runSubprocess(args, stdinBytes);
    const trimmed = stdout.toString("utf8").trim();
    if (trimmed.length > 0) {
      try {
        const parsed = JSON.parse(trimmed) as Extraction;
        if (parsed.schema_version && (code === 0 || code === 3 || code === 4 || code === 5)) {
          return parsed;
        }
      } catch {
        // Fallback to error mapping below.
      }
    }
    throw new BoundParseError(stderr.toString("utf8").trim() || `boundparse exited ${code}`, code);
  }

  private runSubprocess(
    args: string[],
    stdinBytes?: Uint8Array,
  ): Promise<{ code: number; stdout: Buffer; stderr: Buffer }> {
    return new Promise((resolve, reject) => {
      const child = spawn(this.binaryPath, args, {
        shell: false,
        stdio: ["pipe", "pipe", "pipe"],
      });
      const outChunks: Buffer[] = [];
      const errChunks: Buffer[] = [];
      child.stdout.on("data", (d: Buffer) => outChunks.push(d));
      child.stderr.on("data", (d: Buffer) => errChunks.push(d));

      const timer = setTimeout(() => {
        child.kill("SIGKILL");
        reject(new BoundParseError("boundparse subprocess timed out", 6));
      }, this.timeoutMs);

      child.on("error", (err) => {
        clearTimeout(timer);
        reject(new BoundParseError(`spawn failed: ${err.message}`, 7));
      });
      child.on("close", (code) => {
        clearTimeout(timer);
        resolve({
          code: code ?? 9,
          stdout: Buffer.concat(outChunks),
          stderr: Buffer.concat(errChunks),
        });
      });

      if (stdinBytes !== undefined) {
        child.stdin.write(stdinBytes);
      }
      child.stdin.end();
    });
  }
}

export class BoundParseHttpClient {
  private readonly baseUrl: string;
  private readonly bearerToken?: string;

  constructor(baseUrl = "http://127.0.0.1:8777", bearerToken?: string) {
    this.baseUrl = baseUrl.replace(/\/+$/, "");
    this.bearerToken = bearerToken;
  }

  async extractBytes(
    data: Uint8Array,
    filenameHint?: string,
    options: ExtractOptions = {},
  ): Promise<Extraction> {
    const headers: Record<string, string> = {
      "Content-Type": "application/octet-stream",
      "X-BoundParse-Mode": options.mode ?? "best_effort",
      "X-BoundParse-Recursive": options.recursive ? "true" : "false",
      "X-BoundParse-Raw": options.includeRawText ? "true" : "false",
      "X-BoundParse-Ocr": options.ocr ? "true" : "false",
    };
    if (filenameHint) headers["X-BoundParse-Filename"] = filenameHint;
    if (this.bearerToken) headers["Authorization"] = `Bearer ${this.bearerToken}`;

    const resp = await fetch(`${this.baseUrl}/v1/extract`, {
      method: "POST",
      headers,
      body: new Blob([Buffer.from(data)]),
    });
    const text = await resp.text();
    const json = JSON.parse(text) as Extraction & { message?: string; code?: string };
    if (!resp.ok && !json.schema_version) {
      throw new BoundParseError(json.message ?? `HTTP ${resp.status}`, resp.status, json.code);
    }
    return json;
  }
}
