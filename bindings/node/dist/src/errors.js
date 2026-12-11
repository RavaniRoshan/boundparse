export class BoundParseError extends Error {
    exitCode;
    code;
    constructor(message, exitCode, code) {
        super(message);
        this.name = "BoundParseError";
        this.exitCode = exitCode;
        this.code = code;
    }
}
