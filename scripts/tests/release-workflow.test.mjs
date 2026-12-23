import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const workflow = readFileSync(new URL("../../.github/workflows/revo-release.yml", import.meta.url), "utf8");

test("REVO releases are tag-driven, GitHub-only and signed with a REVO-owned key", () => {
  assert.match(workflow, /tags:\s*\["v\*"\]/);
  assert.match(workflow, /REVO_SIGNING_PRIVATE_KEY/);
  assert.match(workflow, /REVO_SIGNING_PRIVATE_KEY_PASSWORD/);
  assert.match(workflow, /releases\/latest|releases\/download|release/);
  assert.match(workflow, /GH_TOKEN:\s*\$\{\{\s*github\.token\s*\}\}/);
  assert.match(workflow, /notes-envelopes/);
  assert.match(workflow, /check-signature/);
  assert.doesNotMatch(workflow, /argustask\.com|gh-proxy|ghfast|cloudflare|discord\.gg|t\.me\/|qm\.qq\.com|winget|scoop/i);
});
