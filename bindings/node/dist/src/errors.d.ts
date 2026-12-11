export declare class BoundParseError extends Error {
    readonly exitCode?: number;
    readonly code?: string;
    constructor(message: string, exitCode?: number, code?: string);
}
