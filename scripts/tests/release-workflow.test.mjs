import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const workflow = readFileSync(new URL("../../.github/workflows/revo-release.yml", import.meta.url), "utf8");

test("REVO releases publish GitHub-only SHA-256 manifests without signing secrets", () => {
  assert.match(workflow, /tags:\s*\["v\*"\]/);
  assert.match(workflow, /SHA-256 update manifests/);
  assert.match(workflow, /scripts\/release\.mjs manifest/);
  assert.match(workflow, /latest-v2\.json/);
  assert.match(workflow, /beta-v2\.json/);
  assert.match(workflow, /SHA256SUMS\.txt/);
  assert.match(workflow, /gh release create/);
  assert.match(workflow, /GH_TOKEN:\s*\$\{\{\s*github\.token\s*\}\}/);
  assert.doesNotMatch(workflow, /REVO_SIGNING_PRIVATE_KEY|notes-envelopes|check-signature/);
  assert.doesNotMatch(workflow, /argustask\.com|gh-proxy|ghfast|cloudflare|discord\.gg|t\.me\/|qm\.qq\.com|winget|scoop/i);
});
