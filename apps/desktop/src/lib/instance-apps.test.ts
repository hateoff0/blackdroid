import { expect, test } from "bun:test";
import { parsePackages } from "./instance-apps";

test("package lines lose their prefix and sort", () => {
  expect(parsePackages("package:com.zeta\npackage:com.alpha\n")).toEqual([
    "com.alpha",
    "com.zeta",
  ]);
});

test("blank lines and surrounding whitespace are ignored", () => {
  expect(parsePackages("\n  package:com.b  \n\npackage:com.a\n")).toEqual([
    "com.a",
    "com.b",
  ]);
});

test("an empty package list stays empty", () => {
  expect(parsePackages("")).toEqual([]);
});
