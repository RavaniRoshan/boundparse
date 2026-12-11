# BoundParse TypeScript / Node SDK

Official isolated Node.js SDK for **BoundParse** (`0.1.0`, schema `1.0`).

```ts
import { BoundParseClient } from "boundparse";

const client = await BoundParseClient.create({ binaryPath: "./target/release/boundparse" });
const result = await client.extractFile("report.pdf", { recursive: false });
console.log(result.completeness.status, result.document.media_type);
```
