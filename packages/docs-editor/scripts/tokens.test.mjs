// The test of the style sheet of the design tokens: node --test scripts/tokens.test.mjs. It
// needs no build. It reads the variables back from the CSS and turns each into the value of
// tokens.json that it stands for, so that a token that is missing, extra or changed fails.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { tokensCss } from "./tokens.mjs";

const tokens = JSON.parse(
  readFileSync(new URL("../../../docs/design-system/tokens.json", import.meta.url), "utf8"),
);

/** The rules of `css`: the selectors of each and its variables by name. */
function rulesOf(css) {
  const text = css.replace(/\/\*.*?\*\//gs, "");
  return [...text.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, selectors, body]) => {
    const declarations = body.split(";").map((line) => line.trim()).filter(Boolean);
    const variables = declarations.map((line) => {
      const [, name, value] = line.match(/^--f-office-([a-z0-9-]+): (.+)$/) ?? assert.fail(line);
      return [name, value];
    });
    assert.equal(new Set(variables.map(([name]) => name)).size, variables.length, "a name twice");
    return { selectors: selectors.split(",").map((one) => one.trim()), variables };
  });
}

/** The number before `unit`, in the unit of tokens.json. */
function amount(value, unit, scale = 1) {
  assert.ok(value.endsWith(unit), `${value} is not in ${unit || "plain numbers"}`);
  const digits = value.slice(0, value.length - unit.length);
  assert.match(digits, /^\d+(\.\d+)?$/);
  return Number(digits) * scale;
}

/** The tokens that the two rules hold, in the form of tokens.json. */
function tokensOf([themed, shared]) {
  const read = { color: {}, sizePx: {}, spacePx: [], type: {}, motionMs: {} };
  for (const [name, value] of themed.variables) {
    const [, light, dark] = value.match(/^light-dark\((\S+), (\S+)\)$/) ?? assert.fail(value);
    assert.match(name, /^color-/);
    read.color[name.slice("color-".length)] = { light, dark };
  }
  const parts = { size: 0, "line-height": 1, weight: 2 };
  for (const [name, value] of shared.variables) {
    const [, group, rest] = name.match(/^([a-z]+)-(.+)$/) ?? assert.fail(name);
    if (group === "size") read.sizePx[rest] = amount(value, "px");
    else if (group === "space") {
      assert.equal(value, `${rest}px`);
      read.spacePx.push(amount(value, "px"));
    } else if (group === "motion") read.motionMs[rest] = amount(value, "ms");
    else if (group === "type") {
      const [, style, part] = rest.match(/^(.+?)-(size|line-height|weight)$/) ?? assert.fail(name);
      read.type[style] ??= [];
      read.type[style][parts[part]] = part === "weight" ? amount(value, "") : amount(value, "rem", 16);
    } else assert.fail(`${name} has no group in tokens.json`);
  }
  return read;
}

test("the style sheet holds every design token in both themes, and nothing else", () => {
  const rules = rulesOf(tokensCss(tokens));
  assert.equal(rules.length, 2);
  assert.deepEqual(tokensOf(rules), tokens);
});

test("the colors are set on each element that can carry a theme", () => {
  const [themed, shared] = rulesOf(tokensCss(tokens));
  const react = readFileSync(new URL("../../docs-react/src/tokens.css", import.meta.url), "utf8");
  const [, selectors] = react.match(/([^{}]+)\{\s*color-scheme: light dark;/) ?? assert.fail();
  const carriers = selectors.split(",").map((one) => one.trim());
  assert.deepEqual(themed.selectors, [":root", ...carriers]);
  assert.deepEqual(shared.selectors, [":root"]);
});

test("a token that the style sheet can't hold stops the build", () => {
  const changed = (change) => {
    const copy = structuredClone(tokens);
    change(copy);
    return () => tokensCss(copy);
  };
  assert.throws(changed((copy) => (copy.shadow = {})), /a group that the style sheet lacks: shadow/);
  assert.throws(changed((copy) => delete copy.color.ink.dark), /ink needs a light and a dark value/);
  assert.throws(changed((copy) => (copy.color.ink.light = "black")), /ink needs a light and a dark/);
  assert.throws(changed((copy) => (copy.color.ink.sepia = "#000000")), /a theme .* lacks: sepia/);
  assert.throws(changed((copy) => (copy.sizePx["tool-height"] = "40px")), /a number belongs/);
});
