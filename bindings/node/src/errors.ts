export class BoundParseError extends Error {
  public readonly exitCode?: number;
  public readonly code?: string;

  constructor(message: string, exitCode?: number, code?: string) {
    super(message);
    this.name = "BoundParseError";
    this.exitCode = exitCode;
    this.code = code;
  }
}
