import type { Detection, DiagnosticEntry, ExtractOptions, Extraction } from "./types.js";
export interface ClientConfig {
    binaryPath?: string;
    timeoutMs?: number;
}
export declare class BoundParseClient {
    private readonly binaryPath;
    private readonly timeoutMs;
    private constructor();
    static create(config?: ClientConfig): Promise<BoundParseClient>;
    detectBytes(data: Uint8Array, filenameHint?: string): Promise<{
        detection: Detection;
        diagnostics: DiagnosticEntry[];
    }>;
    extractFile(filePath: string, options?: ExtractOptions): Promise<Extraction>;
    extractBytes(data: Uint8Array, filenameHint?: string, options?: ExtractOptions): Promise<Extraction>;
    private runExtract;
    private runSubprocess;
}
export declare class BoundParseHttpClient {
    private readonly baseUrl;
    private readonly bearerToken?;
    constructor(baseUrl?: string, bearerToken?: string);
    extractBytes(data: Uint8Array, filenameHint?: string, options?: ExtractOptions): Promise<Extraction>;
}
