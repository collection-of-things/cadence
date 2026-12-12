import { describe, expect, it } from 'vitest';
import { SEARCH_TOP_SECTION_ID, type CatalogEntry, type CatalogPage } from '@cadence/protocol';
import { group, highlight, itemOf, normalize, rank, topHit } from '../search/rank';
import { itemsOfPage, rankResponse } from '../search/instantSearch';

const route = 'apple-musickit' as const;
const provider = 'apple' as const;
const artist = (name: string, id = name): CatalogEntry => ({ kind: 'artist', artist: { kind: 'artist', id, route, provider, name } });
const album = (title: string, by: string): CatalogEntry => ({ kind: 'album', album: { kind: 'album', id: title, route, provider, title, subtitle: by } });
const playlist = (title: string): CatalogEntry => ({ kind: 'playlist', playlist: { kind: 'playlist', id: title, route, provider, title } });
const song = (title: string, by: string, on = ''): CatalogEntry => ({
  kind: 'song',
  track: { id: `${route}:${title}`, route, provider, title, artists: [{ name: by }], album: on, durationMs: 1, source: { kind: 'provider', providerItemId: title }, availability: 'available' },
});

const names = (q: string, entries: CatalogEntry[], prominence = 0.5) =>
  rank(q, entries.map((e) => itemOf(e, prominence))).map((s) => s.item.name);

describe('search ranking', () => {
  it('orders by relevance, not by type', () => {
    const entries = [album('Midnights', 'Taylor Swift'), song('Nights', 'Frank Ocean', 'Blonde'), playlist('Indie Nights'), artist('Nights Like These')];
    expect(names('nights', entries)[0]).toBe('Nights');
    expect(names('taylor', [...entries, artist('Taylor Swift'), playlist('Taylor Swift Essentials')])[0]).toBe('Taylor Swift');
  });

  it('orders sections by their best result', () => {
    const all = rank('frank', [artist('Frank Ocean'), album('Blonde', 'Frank Ocean'), song('Nights', 'Frank Ocean')].map((e) => itemOf(e, 0.5)));
    expect(group(all).map((s) => s.kind)[0]).toBe('artist');
    const songsFirst = rank('blinding', [artist('The Weeknd'), song('Blinding Lights', 'The Weeknd')].map((e) => itemOf(e, 0.5)));
    expect(group(songsFirst).map((s) => s.kind)).toEqual(['song']);
  });

  it('matches words across name, artist and album', () => {
    expect(names('weeknd blinding', [song('Blinding Lights', 'The Weeknd'), song('Save Your Tears', 'The Weeknd')])).toEqual(['Blinding Lights']);
  });

  it('forgives accents, case, punctuation and one typo, but not the first letter', () => {
    expect(names('bjork', [artist('Björk')])).toEqual(['Björk']);
    expect(names('acdc', [artist('AC/DC')])).toEqual(['AC/DC']);
    expect(names('taylr', [artist('Taylor Swift')])).toEqual(['Taylor Swift']);
    expect(names('nights', [song('Green Light', 'Lorde')])).toEqual([]);
  });

  it('keeps typo tolerance off short words and off artist and album names', () => {
    // One edit from "brat" is "beat"; a four-letter query must not pull in a discography.
    const entries = [album('BRAT', 'Charli xcx'), artist('The Beatles'), song('Blackbird', 'The Beatles', 'The Beatles (The White Album)')];
    expect(names('brat', entries)).toEqual(['BRAT']);
    expect(names('acdc', [song('Random Access Memories', 'Daft Punk')])).toEqual([]);
    expect(names('beatels', [artist('The Beatles'), song('Blackbird', 'The Beatles')])).toEqual(['The Beatles']);
  });

  it("finds a band's songs when its name is typed without punctuation", () => {
    expect(names('acdc', [artist('AC/DC'), song('Back In Black', 'AC/DC', 'Back in Black')])).toEqual(['AC/DC', 'Back In Black']);
  });

  it('matches scripts without spaces from the middle, however short the query', () => {
    expect(names('駆け', [song('夜に駆ける', 'YOASOBI')])).toEqual(['夜に駆ける']);
    expect(highlight('夜に駆ける', '駆け')).toEqual([{ text: '夜に', hit: false }, { text: '駆け', hit: true }, { text: 'る', hit: false }]);
    expect(highlight('ﬁre 夜に駆ける', '駆け').find((r) => r.hit)?.text).toBe('駆け');
  });

  it('can find a name made only of punctuation', () => {
    expect(normalize('!!!')).toBe('!!!');
    expect(names('!!!', [artist('!!!'), artist('Frank Ocean')])).toEqual(['!!!']);
  });

  it('lets the provider break ties and leaves no top hit when nothing stands out', () => {
    const items = [itemOf(artist('Nirvana', 'uk'), 0.2), itemOf(artist('Nirvana', 'us'), 0.9)];
    expect(rank('nirvana', items)[0]?.item.key).toBe('artist:us');
    expect(topHit(rank('ivy', [itemOf(song('Johny Hit and Run Paulene', 'X', 'Ivy League Live'), 0.1)]))).toBeNull();
  });

  it('highlights matched word starts, accent-blind', () => {
    expect(highlight('Sigur Rós', 'ros')).toEqual([{ text: 'Sigur ', hit: false }, { text: 'Rós', hit: true }]);
    expect(highlight('Anti-Hero', 'hero').find((r) => r.hit)?.text).toBe('Hero');
  });

  it("keeps Apple's top songs above unrelated exact title matches and includes catalog aliases", () => {
    const page = { sections: [
      { id: SEARCH_TOP_SECTION_ID, title: 'Top Results', entries: [artist('Daft Punk'), song('One More Time', 'Daft Punk')] },
      { id: 'songs', title: 'Songs', entries: [song('Daft Punk', 'Pentatonix'), song('One More Time', 'Daft Punk'), song('An Alias', 'Another')] },
    ] };
    const result = rankResponse('daft punk', itemsOfPage(page));
    expect(result.map((s) => s.item.name)).toEqual(['Daft Punk', 'One More Time', 'Daft Punk', 'An Alias']);
    expect(group(result).find((g) => g.kind === 'song')?.items[0]?.item.name).toBe('One More Time');
  });

  it("weighs Apple's top results above its per-type order", () => {
    const page: CatalogPage = {
      sections: [
        { id: SEARCH_TOP_SECTION_ID, title: 'Top Results', entries: [song('Nights', 'Frank Ocean')] },
        { id: 'search-songs', title: 'Songs', entries: [song('Nights', 'Frank Ocean'), song('Nights Out', 'Metronomy')] },
      ],
    };
    const items = itemsOfPage(page);
    expect(items).toHaveLength(2);
    expect(items.find((i) => i.name === 'Nights')!.prominence).toBeGreaterThan(items.find((i) => i.name === 'Nights Out')!.prominence);
  });
});
