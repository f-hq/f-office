// The style sheet of the package, dist/tokens.css: each design token of the editor as a CSS
// variable, made from docs/design-system/tokens.json, which the editor's own palette holds too.

/** The elements that can carry a theme: the page, and those on which @f-office/docs-react sets
 * `color-scheme`. Each needs the colors itself. A bundler that rewrites light-dark() for older
 * browsers, as Vite does, makes a color take the theme of the element that declares it. */
const THEMED = [":root", ".f-office-docs-root", ".f-office-docs-portal", ".f-office-docs-page"];

/** The size of 1rem in the design, in pixels. */
const REM = 16;

/** The groups of the tokens that have one value for both themes, and the variables of each. */
const GROUPS = {
  sizePx: (sizes) => Object.entries(sizes).map(([name, px]) => [`size-${name}`, pixels(px)]),
  spacePx: (steps) => steps.map((px) => [`space-${px}`, pixels(px)]),
  type: (styles) =>
    Object.entries(styles).flatMap(([name, [size, lineHeight, weight]]) => [
      [`type-${name}-size`, rem(size)],
      [`type-${name}-line-height`, rem(lineHeight)],
      [`type-${name}-weight`, `${number(weight)}`],
    ]),
  motionMs: (times) => Object.entries(times).map(([name, ms]) => [`motion-${name}`, `${number(ms)}ms`]),
};

function number(value) {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0) {
    throw new Error(`a design token holds ${JSON.stringify(value)} where a number belongs`);
  }
  return value;
}

const pixels = (value) => `${number(value)}px`;
const rem = (value) => `${number(value) / REM}rem`;

function color(name, value) {
  const { light, dark, ...rest } = value;
  for (const one of [light, dark]) {
    if (!/^#[0-9a-f]{6}$/.test(one ?? "")) {
      throw new Error(`the color ${name} needs a light and a dark value such as #0f0e0d`);
    }
  }
  if (Object.keys(rest).length !== 0) {
    throw new Error(`the color ${name} has a theme that the style sheet lacks: ${Object.keys(rest)}`);
  }
  return [`color-${name}`, `light-dark(${light}, ${dark})`];
}

function rule(selectors, variables) {
  const lines = variables.map(([name, value]) => `  --f-office-${name}: ${value};\n`);
  return `${selectors.join(",\n")} {\n${lines.join("")}}\n`;
}

/** The text of tokens.css for the parsed tokens.json. It fails on a token that it can't write. */
export function tokensCss(tokens) {
  const { color: colors, ...groups } = tokens;
  const shared = Object.entries(groups).flatMap(([group, values]) => {
    if (!Object.hasOwn(GROUPS, group)) {
      throw new Error(`the design tokens have a group that the style sheet lacks: ${group}`);
    }
    return GROUPS[group](values);
  });
  return [
    "/* The design tokens of the F-Office editor. Generated, do not edit. */\n",
    rule(THEMED, Object.entries(colors).map(([name, value]) => color(name, value))),
    rule([":root"], shared),
  ].join("\n");
}
