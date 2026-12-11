import { execFile, spawn } from "node:child_process";
import { constants as fsConst } from "node:fs";
import { access } from "node:fs/promises";
import path from "node:path";
import { promisify } from "node:util";
import { BoundParseError } from "./errors.js";
const execFileAsync = promisify(execFile);
async function resolveVerifiedBinary(explicit) {
    const chosen = explicit ?? process.env.BOUNDPARSE_BINARY;
    if (!chosen) {
        throw new BoundParseError("explicit binaryPath or BOUNDPARSE_BINARY env var is required; PATH lookup disabled");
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
function buildExtractArgs(sourceArg, filenameHint, opts) {
    const args = [];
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
    binaryPath;
    timeoutMs;
    constructor(binaryPath, timeoutMs) {
        this.binaryPath = binaryPath;
        this.timeoutMs = timeoutMs;
    }
    static async create(config = {}) {
        const bin = await resolveVerifiedBinary(config.binaryPath);
        return new BoundParseClient(bin, config.timeoutMs ?? 35_000);
    }
    async detectBytes(data, filenameHint) {
        const args = ["detect", "-", "--format", "json"];
        if (filenameHint) {
            args.push("--filename", filenameHint);
        }
        const { code, stdout, stderr } = await this.runSubprocess(args, data);
        if (code !== 0) {
            throw new BoundParseError(stderr.toString("utf8").trim() || `detect exited ${code}`, code);
        }
        return JSON.parse(stdout.toString("utf8"));
    }
    async extractFile(filePath, options = {}) {
        const abs = path.resolve(filePath);
        const args = buildExtractArgs(abs, path.basename(abs), options);
        return this.runExtract(args);
    }
    async extractBytes(data, filenameHint, options = {}) {
        const args = buildExtractArgs("-", filenameHint, options);
        return this.runExtract(args, data);
    }
    async runExtract(args, stdinBytes) {
        const { code, stdout, stderr } = await this.runSubprocess(args, stdinBytes);
        const trimmed = stdout.toString("utf8").trim();
        if (trimmed.length > 0) {
            try {
                const parsed = JSON.parse(trimmed);
                if (parsed.schema_version && (code === 0 || code === 3 || code === 4 || code === 5)) {
                    return parsed;
                }
            }
            catch {
                // Fallback to error mapping below.
            }
        }
        throw new BoundParseError(stderr.toString("utf8").trim() || `boundparse exited ${code}`, code);
    }
    runSubprocess(args, stdinBytes) {
        return new Promise((resolve, reject) => {
            const child = spawn(this.binaryPath, args, {
                shell: false,
                stdio: ["pipe", "pipe", "pipe"],
            });
            const outChunks = [];
            const errChunks = [];
            child.stdout.on("data", (d) => outChunks.push(d));
            child.stderr.on("data", (d) => errChunks.push(d));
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
    baseUrl;
    bearerToken;
    constructor(baseUrl = "http://127.0.0.1:8777", bearerToken) {
        this.baseUrl = baseUrl.replace(/\/+$/, "");
        this.bearerToken = bearerToken;
    }
    async extractBytes(data, filenameHint, options = {}) {
        const headers = {
            "Content-Type": "application/octet-stream",
            "X-BoundParse-Mode": options.mode ?? "best_effort",
            "X-BoundParse-Recursive": options.recursive ? "true" : "false",
            "X-BoundParse-Raw": options.includeRawText ? "true" : "false",
            "X-BoundParse-Ocr": options.ocr ? "true" : "false",
        };
        if (filenameHint)
            headers["X-BoundParse-Filename"] = filenameHint;
        if (this.bearerToken)
            headers["Authorization"] = `Bearer ${this.bearerToken}`;
        const resp = await fetch(`${this.baseUrl}/v1/extract`, {
            method: "POST",
            headers,
            body: new Blob([Buffer.from(data)]),
        });
        const text = await resp.text();
        const json = JSON.parse(text);
        if (!resp.ok && !json.schema_version) {
            throw new BoundParseError(json.message ?? `HTTP ${resp.status}`, resp.status, json.code);
        }
        return json;
    }
}
