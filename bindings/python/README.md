# BoundParse Python SDK

Official isolated Python client for **BoundParse** (`0.1.0`, schema `1.0`).

Untrusted documents execute exclusively inside the isolated `boundparse` / `boundparse-worker` process boundary or HTTP service (never inside the Python interpreter heap and without holding the Python GIL).

```python
from pathlib import Path
from boundparse import BoundParseClient, ExtractOptions

client = BoundParseClient(binary_path=Path("./target/release/boundparse"))
result = client.extract_file(Path("report.pdf"), ExtractOptions(recursive=False))
print(result.completeness.status, result.text())
```
