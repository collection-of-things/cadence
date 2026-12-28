/**
 * The InnerTube calls music.youtube.com makes for its own pages. Requests go
 * through the provider partition's network stack, so they carry the same
 * account, cookies (which rotate) and browser as the playback view.
 *
 * YouTube publishes no API for this. The page's own configuration says which
 * client version and which of the account's channels to ask as.
 */

import { createHash } from "node:crypto";
import type { RouteErrorCode } from "@cadence/protocol";

export const YTM_ORIGIN = "https://music.youtube.com";
/** Two in a row (the page, then the request) end inside the host's 30 seconds. */
const REQUEST_TIMEOUT_MS = 14_000;

export class CatalogError extends Error {
  constructor(
    message: string,
    readonly retriable: boolean,
    readonly code?: RouteErrorCode,
  ) {
    super(message);
    this.name = "CatalogError";
  }
}

export const signInToYouTubeMusic = (what: string): CatalogError =>
  new CatalogError(`Sign in to YouTube Music ${what}.`, false, "unauthenticated");

/** What a client needs from the provider partition. */
export interface InnertubeSession {
  /** `fetch` inside the partition, cookies included. */
  fetch(url: string, init?: RequestInit): Promise<Response>;
  /** The cookies the partition holds for music.youtube.com. */
  cookies(): Promise<ReadonlyMap<string, string>>;
}

/** The Google account in a partition's cookies; "" when signed out. */
export function accountCookie(cookies: ReadonlyMap<string, string>): string {
  return cookies.get("__Secure-3PAPISID") ?? cookies.get("SAPISID") ?? "";
}

interface PageConfig {
  signedIn: boolean;
  clientVersion: string;
  visitorData?: string;
  sessionIndex: string;
  /** The brand channel the listener uses YouTube Music as, when it isn't their main one. */
  channel?: string;
}

/** A client version close enough to today's for a page that did not say. */
function datedVersion(): string {
  return `1.${new Date().toISOString().slice(0, 10).replaceAll("-", "")}.01.00`;
}

function pageConfig(html: string): PageConfig {
  const read = (key: string): string | undefined => {
    const raw = html.match(new RegExp(`"${key}":("(?:[^"\\\\]|\\\\.)*")`))?.[1];
    try {
      return raw === undefined ? undefined : (JSON.parse(raw) as string) || undefined;
    } catch {
      return undefined;
    }
  };
  const visitorData = read("VISITOR_DATA");
  const channel = read("DELEGATED_SESSION_ID");
  return {
    signedIn: /"LOGGED_IN":true/.test(html),
    clientVersion: read("INNERTUBE_CLIENT_VERSION") ?? datedVersion(),
    sessionIndex: read("SESSION_INDEX") ?? "0",
    ...(visitorData !== undefined ? { visitorData } : {}),
    ...(channel !== undefined ? { channel } : {}),
  };
}

/** `logged_in` as the reply's own telemetry reports it; null when it doesn't say. */
function replyLoggedIn(reply: unknown): boolean | null {
  const services = (reply as { responseContext?: { serviceTrackingParams?: { params?: { key?: string; value?: string }[] }[] } })
    ?.responseContext?.serviceTrackingParams;
  for (const service of services ?? []) {
    const value = service.params?.find((param) => param.key === "logged_in")?.value;
    if (value === "0" || value === "1") return value === "1";
  }
  return null;
}

export interface InnertubeReply {
  data: unknown;
  /** Whether YouTube answered as the signed-in listener. */
  signedIn: boolean;
}

export class InnertubeClient {
  private config: { account: string; page: Promise<PageConfig> } | null = null;

  constructor(private readonly session: InnertubeSession) {}

  /** The account whose cookies the partition holds now; "" when signed out. */
  async account(): Promise<string> {
    return accountCookie(await this.session.cookies());
  }

  /** Read YouTube Music's page again and see whether it knows the listener. */
  async signedIn(): Promise<boolean> {
    this.config = null;
    return (await this.pageFor(await this.account())).signedIn;
  }

  private pageFor(account: string): Promise<PageConfig> {
    if (this.config?.account === account) return this.config.page;
    const page = this.request(`${YTM_ORIGIN}/`)
      .then((res) => res.text())
      .then(pageConfig);
    const config = { account, page };
    this.config = config;
    // A failed read is asked again by the next request.
    page.catch(() => {
      if (this.config === config) this.config = null;
    });
    return page;
  }

  private async request(url: string, init: RequestInit = {}): Promise<Response> {
    let res: Response;
    try {
      res = await this.session.fetch(url, { ...init, signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS) });
    } catch (e) {
      if ((e as Error).name === "TimeoutError") {
        throw new CatalogError("YouTube Music took too long to answer. Try again.", true);
      }
      throw new CatalogError("Can't reach YouTube Music. Check your internet connection.", true, "offline");
    }
    if (res.ok) return res;
    if (res.status === 401) throw signInToYouTubeMusic("again to continue");
    if (res.status === 429) {
      throw new CatalogError("YouTube Music is limiting requests. Wait a minute, then try again.", true);
    }
    throw new CatalogError(`YouTube Music had a problem (error ${res.status}). Try again.`, true);
  }

  async post(endpoint: "browse" | "search" | "next" | "like/like", body: Record<string, unknown>): Promise<InnertubeReply> {
    const account = await this.account();
    const page = await this.pageFor(account);
    const headers: Record<string, string> = {
      "content-type": "application/json",
      origin: YTM_ORIGIN,
      "x-origin": YTM_ORIGIN,
    };
    if (page.visitorData !== undefined) headers["x-goog-visitor-id"] = page.visitorData;
    if (account !== "") {
      const now = Math.floor(Date.now() / 1000);
      const hash = createHash("sha1").update(`${now} ${account} ${YTM_ORIGIN}`).digest("hex");
      headers.authorization = `SAPISIDHASH ${now}_${hash}`;
      headers["x-goog-authuser"] = page.sessionIndex;
      if (page.channel !== undefined) headers["x-goog-pageid"] = page.channel;
    }
    const res = await this.request(`${YTM_ORIGIN}/youtubei/v1/${endpoint}?prettyPrint=false`, {
      method: "POST",
      headers,
      body: JSON.stringify({
        // Titles that tell sections apart are read in English, the language of the app.
        context: { client: { clientName: "WEB_REMIX", clientVersion: page.clientVersion, hl: "en" }, user: {} },
        ...body,
      }),
    });
    let data: unknown;
    try {
      data = await res.json();
    } catch {
      throw unreadable();
    }
    return { data, signedIn: replyLoggedIn(data) ?? account !== "" };
  }
}

/** A reply that arrived but isn't in a shape Cadence knows. */
export const unreadable = (): CatalogError =>
  new CatalogError("YouTube Music sent something Cadence couldn't read. Try again.", true);
