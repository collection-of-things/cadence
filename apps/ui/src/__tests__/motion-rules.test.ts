import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

const SRC = join(__dirname, '..');

function cssFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return cssFiles(path);
    return name.endsWith('.css') ? [path] : [];
  });
}

// DESIGN.md › Motion: ease-in starts slowly, delaying the moment the user is watching.
describe('motion rules', () => {
  it('never uses ease-in in UI CSS', () => {
    const hits = cssFiles(SRC).flatMap((file) =>
      readFileSync(file, 'utf8')
        .split('\n')
        .flatMap((line, i) => (/\bease-in\b(?!-out)/.test(line) ? [`${relative(SRC, file)}:${i + 1}`] : [])),
    );
    expect(hits).toEqual([]);
  });
});
