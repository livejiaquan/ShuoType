import { describe, expect, it } from "vitest";
import { parseDictionaryImport } from "./dictionaryImport";

describe("parseDictionaryImport", () => {
  it("strips BOM, CRLF, whitespace, blanks and comments before the first header", () => {
    expect(parseDictionaryImport('\uFEFF # 註解\r\n\r\n word \r\n ShuoType \r\n# skip\r\nCodex\r\n', [], [])).toEqual({
      items: [{ kind: "vocabulary", term: "ShuoType" }, { kind: "vocabulary", term: "Codex" }], skipped: [],
    });
  });
  it.each(["term", "word", "詞", "詞彙", "單字", "from,to", "錯字,正確", "from\tto"])("skips the first %s header", (header) => {
    expect(parseDictionaryImport(`${header}\nShuoType`, [], []).items).toEqual([{ kind: "vocabulary", term: "ShuoType" }]);
  });
  it("treats header words after the first data row as actual words", () => {
    expect(parseDictionaryImport("ShuoType\nword\nfrom,to", [], []).items).toEqual([
      { kind: "vocabulary", term: "ShuoType" }, { kind: "vocabulary", term: "word" }, { kind: "replacement", from: "from", to: "to" },
    ]);
  });
  it("parses comma/tab pairs and quoted delimiters and escaped quotes in file order", () => {
    expect(parseDictionaryImport('Cloude,Claude\n"a,b"\t"c\td"\n"say ""hello"""\n " x " , " y " ', [], []).items).toEqual([
      { kind: "replacement", from: "Cloude", to: "Claude" },
      { kind: "replacement", from: "a,b", to: "c\td" },
      { kind: "vocabulary", term: 'say "hello"' },
      { kind: "replacement", from: "x", to: "y" },
    ]);
  });
  it.each(['a,b,c', 'a\tb\tc', ',b', 'a,', '\tb', 'a\t', 'a\tb\t', '\ta\tb', '""', '"a", " "', '"unclosed', 'a"b', '"a"b,c', 'a\u0000b'])("rejects malformed row %s", (line) => {
    expect(parseDictionaryImport(line, [], [])).toEqual({ items: [], skipped: [{ line, reason: "invalid" }] });
  });
  it("deduplicates trimmed terms and replacement sources without changing case or overwriting rules", () => {
    expect(parseDictionaryImport(" Manual \nmanual\nmanual\n Cloude ,Else\nnew,New\nnew,Other", [" Manual "], [{ from: " Cloude ", to: "Claude" }])).toEqual({
      items: [{ kind: "vocabulary", term: "manual" }, { kind: "replacement", from: "new", to: "New" }],
      skipped: [
        { line: " Manual ", reason: "duplicate" }, { line: "manual", reason: "duplicate" },
        { line: " Cloude ,Else", reason: "conflict" }, { line: "new,Other", reason: "conflict" },
      ],
    });
  });
  it("allows 200 Unicode characters per field and rejects either longer field", () => {
    const boundary = "𠮷".repeat(200), long = "字".repeat(201);
    expect(parseDictionaryImport(`${boundary}\n${long}\n${long},ok\nok,${long}`, [], [])).toEqual({
      items: [{ kind: "vocabulary", term: boundary }],
      skipped: [{ line: long, reason: "too_long" }, { line: `${long},ok`, reason: "too_long" }, { line: `ok,${long}`, reason: "too_long" }],
    });
  });
  it("counts only accepted entries towards the shared 500-item limit", () => {
    const lines = ["# comment", "Existing", "a,b,c", ...Array.from({ length: 499 }, (_, i) => `Word${i}`), "wrong,right", "Extra", "last,Last"];
    const result = parseDictionaryImport(lines.join("\n"), ["Existing"], []);
    expect(result.items).toHaveLength(500);
    expect(result.items[499]).toEqual({ kind: "replacement", from: "wrong", to: "right" });
    expect(result.skipped).toEqual([
      { line: "Existing", reason: "duplicate" }, { line: "a,b,c", reason: "invalid" },
      { line: "Extra", reason: "over_limit" }, { line: "last,Last", reason: "over_limit" },
    ]);
  });
  it("respects the 1000-term total while still accepting fixed replacements", () => {
    const existing = Array.from({ length: 999 }, (_, i) => `Existing${i}`);
    expect(parseDictionaryImport("Last\nExtra\nwrong,right", existing, [])).toEqual({
      items: [{ kind: "vocabulary", term: "Last" }, { kind: "replacement", from: "wrong", to: "right" }],
      skipped: [{ line: "Extra", reason: "over_limit" }],
    });
  });
  it("returns an empty preview for an empty or comment-only file", () => {
    expect(parseDictionaryImport("\uFEFF\n # comment\n", [], [])).toEqual({ items: [], skipped: [] });
  });
});

it("p06 rejects conflicting replacement sources using case and optional whitespace matching", () => {
  const preview = parseDictionaryImport("foo,First\nFOO,Second\nMy Torch,One\nmytorch,Two", [], []);
  expect(preview.items).toEqual([{ kind: "replacement", from: "foo", to: "First" }, { kind: "replacement", from: "My Torch", to: "One" }]);
  expect(preview.skipped.map((row) => row.reason)).toEqual(["conflict", "conflict"]);
  expect(parseDictionaryImport("FOO,Second", [], [{ from: "foo", to: "First" }]).items).toEqual([]);
});
