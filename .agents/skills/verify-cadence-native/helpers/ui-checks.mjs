/**
 * Checks that hold for any part of the UI, so a new page, label or overlay is covered by pointing
 * one of these at it rather than by a test of its own.
 */

const shown = (e) => e.opacity > 0.05 && e.layerOpacity > 0.05 && e.rect[2] > 0 && e.rect[3] > 0;
const contains = ([x, y, w, h], [px, py]) => px >= x && px <= x + w && py >= y && py <= y + h;
const overlap = (a, b) => [
  Math.min(a[0] + a[2], b[0] + b[2]) - Math.max(a[0], b[0]),
  Math.min(a[1] + a[3], b[1] + b[3]) - Math.max(a[1], b[1]),
];
const name = (e) => e.key ?? e.path.split("/").at(-1);

/** Where an element is laid out, without the motion it may be in the middle of. */
const layout = (e) => e.target ?? e.rect;

/** Labels drawn in a box smaller than their text, so some of it is cut off without an ellipsis. */
export function croppedText(tree) {
  return tree.elements
    .filter((e) => e.text && e.textSize && shown(e) && !e.truncate)
    .filter((e) => layout(e)[2] < e.textSize[0] - 1 || layout(e)[3] < e.textSize[1] - 1)
    .map((e) => `${name(e)} "${e.text.slice(0, 40)}" ${layout(e)[2].toFixed(0)}x${layout(e)[3].toFixed(0)} of ${e.textSize.map((v) => v.toFixed(0)).join("x")}`);
}

/** The part of an element that shows inside every container that clips it, as Rune cuts its tooltip. */
function visible(tree, e) {
  const clips = tree.elements.filter((c) => c.clips && e.path.startsWith(`${c.path}/`)).map(layout);
  const [x, y, w, h] = layout(e);
  const left = Math.max(x, ...clips.map((c) => c[0]));
  const top = Math.max(y, ...clips.map((c) => c[1]));
  return [left, top, Math.min(x + w, ...clips.map((c) => c[0] + c[2])) - left, Math.min(y + h, ...clips.map((c) => c[1] + c[3])) - top];
}

/** Two tooltips over the same spot: macOS picks by rectangle, so the wrong one can show. */
export function clashingTooltips(tree) {
  const tips = tree.elements
    .filter((e) => e.help && shown(e) && !e.inert)
    .map((e) => ({ e, rect: visible(tree, e) }))
    .filter(({ rect }) => rect[2] > 0 && rect[3] > 0);
  const clashes = [];
  tips.forEach(({ e: a, rect }, i) => {
    for (const { e: b, rect: other } of tips.slice(i + 1)) {
      const [w, h] = overlap(rect, other);
      if (w > 1 && h > 1 && a.help !== b.help) clashes.push(`${name(a)} "${a.help}" / ${name(b)} "${b.help}"`);
    }
  });
  return clashes;
}

export const isInside = (e, key) => e.path.split("/").includes(key);
const reacts = (e) => e.hover !== undefined || e.role === "button" || e.role === "row";

/** What a stray click could change, for comparing before and after. Rows by layout, not mid-motion. */
function fingerprint(tree, key) {
  return {
    heading: tree.heading(),
    playing: tree.byKey(/^docked-open-/)?.key,
    state: tree.byKey("docked-play")?.name,
    menu: tree.nodes.some((n) => n.role === "menu-item"),
    behind: tree.elements.filter((e) => /^(row|button)$/.test(e.role) && !isInside(e, key)).map((e) => `${e.key}@${Math.round(layout(e)[1])}`).join(" "),
  };
}

const changes = (a, b) => Object.keys(a).filter((k) => a[k] !== b[k]).map((k) => (k === "behind" ? "the page moved" : `${k}: ${a[k]} -> ${b[k]}`));

/**
 * Presses, right-clicks, hovers and scrolls all over the bare surface of an overlay, and returns
 * everything behind it that reacted. Reports a problem too when nothing lies behind the overlay, or
 * when the same probe beside it gets no reaction, since a clean result would then mean nothing.
 */
export async function reachesThrough(app, key, { clicks = true, step = 22 } = {}) {
  const tree = await app.tree();
  const overlay = tree.element(key);
  if (!overlay) return [`${key} is not on screen`];
  const own = tree.elements.filter((e) => isInside(e, key));
  const controls = own.filter((e) => e !== overlay && (e.focusable || e.role === "button" || e.role === "slider")).map((e) => e.rect);
  const behind = tree.elements.filter(
    (e) => reacts(e) && shown(e) && !e.inert && !isInside(e, key) && !overlay.path.startsWith(`${e.path}/`),
  );

  const [x, y, w, h] = overlay.rect;
  const points = [];
  for (let py = y + 12; py <= y + h - 12; py += step) {
    for (let px = x + 12; px <= x + w - 12; px += step) {
      const at = [px, py];
      if (!controls.some((r) => contains(r, at)) && behind.some((e) => contains(e.rect, at))) points.push(at);
    }
  }
  if (points.length === 0) return [`nothing that reacts lies behind ${key}, so this shows nothing`];

  const problems = new Set();
  const hovered = (t) => t.elements.filter((e) => e.hover > 0 && !isInside(e, key) && !overlay.path.startsWith(`${e.path}/`));

  // The probe has to see a reaction where there is no overlay.
  const open = behind.flatMap((e) => {
    const [ex, ey, ew, eh] = e.rect;
    return [[ex + ew / 2, ey + 3], [ex + ew / 2, ey + eh - 3], [ex + 3, ey + eh / 2], [ex + ew - 3, ey + eh / 2]];
  }).filter((at) => !contains(overlay.rect, at) && contains([0, 0, ...tree.viewport], at));
  let seen = false;
  for (const [px, py] of open.slice(0, 12)) {
    await app.input({ type: "move", x: px, y: py });
    if (hovered(await app.tree()).length > 0) {
      seen = true;
      break;
    }
  }
  if (!seen) problems.add(`nothing beside ${key} reacts to the pointer, so this shows nothing`);

  for (const [px, py] of points) {
    await app.input({ type: "move", x: px, y: py });
    for (const e of hovered(await app.tree())) {
      // A hover that is still fading out from the last point is not a new one.
      if (contains(e.rect, [px, py])) problems.add(`hover reached ${name(e)} at ${px.toFixed(0)},${py.toFixed(0)}`);
    }
  }
  if (clicks) {
    const before = fingerprint(tree, key);
    const at = (type, more = {}) => points.map(([px, py]) => ({ type, x: px, y: py, ...more }));
    for (const [what, events] of [
      ["a click", at("tap")],
      ["a double click", at("double-click")],
      ["a right-click", at("secondary-click")],
      ["scrolling", at("wheel", { dx: 0, dy: -40 })],
    ]) {
      await app.input(events);
      const changed = changes(before, fingerprint(await app.tree(), key));
      if (changed.length > 0) {
        problems.add(`${what} on ${key} reached what is behind it (${changed.join(", ")})`);
        break;
      }
    }
  }
  return [...problems];
}
