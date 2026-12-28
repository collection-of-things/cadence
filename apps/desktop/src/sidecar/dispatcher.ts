/**
 * Newline-delimited JSON dispatcher for the DRM provider sidecar.
 *
 * Wire shapes (one object per line):
 *   request:  {"id":1,"route":"apple-musickit","method":"play","params":{...}}
 *   response: {"id":1,"value":...} or {"id":1,"error":{"message","code","retriable"}}
 *   event:    {"event":{"route":"apple-musickit","data":{"kind":"position",...}}}
 *
 * This module deliberately has no Electron import so the dispatcher is
 * testable with fake adapters. Nothing here writes except the supplied line
 * sink, which must be stdout in the real process.
 */

import type {
  AdapterEvent,
  CatalogRequest,
  PlaybackLease,
  QueueItem,
  RouteAdapter,
  RouteId,
} from "@cadence/protocol";
import { createInterface } from "node:readline";
import type { Readable } from "node:stream";

export interface EqBandLike {
  freqHz: number;
  gainDb: number;
}

/** Optional provider methods that sit outside the fixed TypeScript contract. */
export type SidecarRouteAdapter = RouteAdapter & {
  setEq?(bands: readonly EqBandLike[]): Promise<void>;
  restoreAfterEngineRestart?(item: QueueItem, positionMs: number): Promise<void>;
};

export type AdapterFactory = () => SidecarRouteAdapter;
export type WriteLine = (line: string) => void;

export interface SidecarHostHooks {
  status?(): Promise<unknown> | unknown;
  memory?(): Promise<unknown> | unknown;
}

export interface DispatcherOptions {
  adapters: ReadonlyMap<RouteId, AdapterFactory>;
  write: WriteLine;
  host?: SidecarHostHooks;
  /** Awaited before every request; the real entrypoint uses it for app.ready
   * and the Widevine component wait. */
  beforeRequest?(): Promise<void>;
}

interface RequestWire {
  id?: unknown;
  route?: unknown;
  method?: unknown;
  params?: unknown;
}

function bad(message: string): Error & { retriable: boolean } {
  return Object.assign(new Error(message), { retriable: false });
}

function required<T>(value: T | null | undefined, name: string): T {
  if (value === null || value === undefined) throw bad(`sidecar request is missing ${name}`);
  return value;
}

export function wireError(cause: unknown): { message: string; retriable: boolean; code?: string } {
  const error = cause instanceof Error ? cause : new Error(String(cause));
  const carrier = cause as { retriable?: unknown; code?: unknown };
  return {
    message: error.message || String(cause),
    retriable: typeof carrier?.retriable === "boolean" ? carrier.retriable : true,
    ...(typeof carrier?.code === "string" ? { code: carrier.code } : {}),
  };
}

export class SidecarDispatcher {
  private readonly adapters = new Map<RouteId, SidecarRouteAdapter>();

  constructor(private readonly opts: DispatcherOptions) {}

  /** Adapters already materialized by a route's first use. */
  createdAdapters(): SidecarRouteAdapter[] {
    return [...this.adapters.values()];
  }

  private adapter(route: RouteId): SidecarRouteAdapter {
    const existing = this.adapters.get(route);
    if (existing) return existing;
    const factory = this.opts.adapters.get(route);
    if (!factory) throw bad(`route "${route}" is not available in the sidecar`);
    const adapter = factory();
    adapter.onEvent((data: AdapterEvent) => {
      this.write({ event: { route, data } });
    });
    this.adapters.set(route, adapter);
    return adapter;
  }

  private write(value: unknown): void {
    this.opts.write(`${JSON.stringify(value)}\n`);
  }

  async handleLine(line: string): Promise<void> {
    let id: unknown = null;
    try {
      if (line.trim() === "") return;
      let request: RequestWire;
      try {
        request = JSON.parse(line) as RequestWire;
      } catch {
        throw bad("sidecar request is not valid JSON");
      }
      id = request.id;
      if ((typeof id !== "number" || !Number.isInteger(id) || id < 0) && typeof id !== "string") {
        throw bad("sidecar request id must be a string or non-negative integer");
      }
      if (typeof request.method !== "string" || request.method.length === 0) {
        throw bad("sidecar request is missing method");
      }
      await this.opts.beforeRequest?.();
      const value = await this.dispatch(
        request.method,
        typeof request.route === "string" ? (request.route as RouteId) : undefined,
        request.params,
      );
      this.write({ id, value: value === undefined ? null : value });
    } catch (cause) {
      if (id === null || typeof id === "number" || typeof id === "string") {
        this.write({ id, error: wireError(cause) });
      }
    }
  }

  private async dispatch(method: string, route: RouteId | undefined, rawParams: unknown): Promise<unknown> {
    if (method === "host.status") {
      if (!this.opts.host?.status) throw bad("host.status is not available");
      return this.opts.host.status();
    }
    if (method === "host.memory") {
      if (!this.opts.host?.memory) throw bad("host.memory is not available");
      return this.opts.host.memory();
    }
    if (route === undefined) throw bad(`sidecar method ${method} is missing route`);
    const adapter = this.adapter(route);
    const params = (rawParams ?? {}) as Record<string, unknown>;

    const optional = (name: string): ((...args: unknown[]) => Promise<unknown>) => {
      const fn = (adapter as unknown as Record<string, unknown>)[name];
      if (typeof fn !== "function") {
        throw bad(`${name} is not available for route "${route}"`);
      }
      return fn as (...args: unknown[]) => Promise<unknown>;
    };

    switch (method) {
      case "capabilities":
        return adapter.capabilities();
      case "prepare":
        return adapter.prepare((params.item ?? undefined) as QueueItem | undefined);
      case "play": {
        const item = required(params.item as QueueItem | undefined, "item");
        const lease = required(params.lease as PlaybackLease | undefined, "lease");
        const opts: { positionMs?: number } = {};
        if (typeof params.positionMs === "number") opts.positionMs = params.positionMs;
        return adapter.play(item, lease, opts);
      }
      case "pause":
        return adapter.pause(required(params.lease as PlaybackLease | undefined, "lease"));
      case "resume":
        return adapter.resume(required(params.lease as PlaybackLease | undefined, "lease"));
      case "stop":
        return adapter.stop(required(params.lease as PlaybackLease | undefined, "lease"));
      case "seek":
        return adapter.seek(
          required(params.lease as PlaybackLease | undefined, "lease"),
          required(params.positionMs as number | undefined, "positionMs"),
        );
      case "setVolume":
        return adapter.setVolume(required(params.volume as number | undefined, "volume"));
      case "prefetch":
        return optional("prefetch").call(
          adapter,
          required(params.item as QueueItem | undefined, "item"),
        );
      case "clearPrefetch":
        return optional("clearPrefetch").call(adapter);
      case "releaseIdle":
        return optional("releaseIdle").call(adapter);
      case "setFidelityMode":
        return optional("setFidelityMode").call(
          adapter,
          required(params.enabled as boolean | undefined, "enabled"),
        );
      case "setReplayGain":
        return optional("setReplayGain").call(
          adapter,
          required(params.enabled as boolean | undefined, "enabled"),
        );
      case "setSpectrum":
        return optional("setSpectrum").call(
          adapter,
          required(params.enabled as boolean | undefined, "enabled"),
        );
      case "setEq":
        return optional("setEq").call(
          adapter,
          required(params.bands as readonly EqBandLike[] | undefined, "bands"),
        );
      case "restoreAfterEngineRestart":
        return optional("restoreAfterEngineRestart").call(
          adapter,
          required(params.item as QueueItem | undefined, "item"),
          required(params.positionMs as number | undefined, "positionMs"),
        );
      case "search":
        return optional("search").call(
          adapter,
          required(params.text as string | undefined, "text"),
        );
      case "catalog":
        return optional("catalog").call(
          adapter,
          required(params.request as CatalogRequest | undefined, "request"),
        );
      case "signIn":
        return optional("signIn").call(adapter);
      case "signOut":
        return optional("signOut").call(adapter);
      case "dispose":
        return adapter.dispose();
      default:
        throw bad(`unknown sidecar method "${method}"`);
    }
  }
}

/** Attach a dispatcher to a stdin-like stream. Returns an unsubscribe function. */
export function serveSidecarInput(
  input: Readable,
  dispatcher: SidecarDispatcher,
  onClosed: () => void,
): () => void {
  const lines = createInterface({ input, crlfDelay: Infinity });
  const onLine = (line: string) => {
    void dispatcher.handleLine(line).catch(() => {
      // handleLine contains its own response error path; this is only a
      // final guard against stdout/write failures tearing down the process.
    });
  };
  lines.on("line", onLine);
  lines.once("close", onClosed);
  input.once("end", () => lines.close());
  return () => {
    lines.off("line", onLine);
    lines.close();
  };
}
