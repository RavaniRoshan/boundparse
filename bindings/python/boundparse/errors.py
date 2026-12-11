from __future__ import annotations


class BoundParseError(Exception):
    def __init__(self, message: str, exit_code: int | None = None, code: str | None = None) -> None:
        super().__init__(message)
        self.exit_code = exit_code
        self.code = code


class ConfigError(BoundParseError):
    pass


class UnsupportedMediaError(BoundParseError):
    pass


class PartialExtractionError(BoundParseError):
    pass


class ParseFailureError(BoundParseError):
    pass


class LimitExceededError(BoundParseError):
    pass


class IoError(BoundParseError):
    pass


class IsolationUnavailableError(BoundParseError):
    pass


def raise_for_exit_code(exit_code: int, stderr: str) -> None:
    msg = stderr.strip() or f"boundparse failed with exit code {exit_code}"
    mapping: dict[int, type[BoundParseError]] = {
        2: ConfigError,
        3: UnsupportedMediaError,
        4: PartialExtractionError,
        5: ParseFailureError,
        6: LimitExceededError,
        7: IoError,
        8: IsolationUnavailableError,
    }
    exc_cls = mapping.get(exit_code, BoundParseError)
    raise exc_cls(msg, exit_code=exit_code)
