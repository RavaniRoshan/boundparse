import assert from "node:assert/strict";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { BoundParseClient, BoundParseError } from "../src/index.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, "../../../../");
const BIN = path.join(REPO_ROOT, "target/debug/boundparse");

test("rejects missing binaryPath (no unsanitized PATH lookup)", async () => {
  await assert.rejects(() => BoundParseClient.create(), BoundParseError);
});

test("Node SDK extracts DOCX, PDF, and EML recursively inside isolated worker", async () => {
  const client = await BoundParseClient.create({ binaryPath: BIN });

  const docx = await client.extractFile(
    path.join(REPO_ROOT, "fixtures/legal/09_master_service_agreement.docx"),
  );
  assert.equal(docx.schema_version, "1.0");
  assert.equal(docx.completeness.status, "complete");
  assert.equal(docx.operational?.isolation_level, "standard");
  const docxText = docx.document.blocks.map((b) => b.text ?? "").join("\n");
  assert.ok(docxText.includes("Scope of Services"));

  const det = await client.detectBytes(Buffer.from('{"k":1}'), "sample.json");
  assert.equal(det.detection.mime, "application/json");

  const eml = await client.extractFile(
    path.join(REPO_ROOT, "fixtures/legal/15_counsel_correspondence.eml"),
    { recursive: true },
  );
  assert.equal(eml.embedded.length, 1);
  assert.equal(eml.embedded[0]?.state, "extracted");

  const enc = await client.extractFile(
    path.join(REPO_ROOT, "fixtures/adversarial/encrypted.pdf"),
  );
  assert.equal(enc.completeness.status, "unsupported");
});
