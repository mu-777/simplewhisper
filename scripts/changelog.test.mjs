import assert from "node:assert/strict";
import { test } from "node:test";
import { extract, stamp } from "./changelog.mjs";

const base = `# Changelog

<!-- guide -->

## [Unreleased]

### Added
| 変わったこと(システム) | ユーザーにとって |
|---|---|
| a | b |

[Unreleased]: https://github.com/mu-777/simplewhisper/commits/main
`;

test("stamp turns [Unreleased] into the version section and fixes links", () => {
  const out = stamp(base, "0.1.0", "2026-12-10");
  assert.match(out, /## \[Unreleased\]\n\n## \[0\.1\.0\] - 2026-12-10\n/);
  assert.match(out, /\[Unreleased\]: https:\/\/github\.com\/mu-777\/simplewhisper\/compare\/v0\.1\.0\.\.\.HEAD/);
  assert.match(out, /\[0\.1\.0\]: https:\/\/github\.com\/mu-777\/simplewhisper\/releases\/tag\/v0\.1\.0/);
  assert.throws(() => stamp(out, "0.1.0", "2026-12-10"));
});

test("extract returns the body without link definitions and fails when empty", () => {
  const out = stamp(base, "0.1.0", "2026-12-10");
  const body = extract(out, "0.1.0");
  assert.match(body, /^### Added/);
  assert.doesNotMatch(body, /\]: https/);
  assert.throws(() => extract(out, "0.2.0"));
  assert.throws(() => extract(stamp(out, "0.2.0", "2026-12-11"), "0.2.0"));
});
