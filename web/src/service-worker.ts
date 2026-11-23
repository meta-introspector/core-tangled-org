/// <reference lib="webworker" />
import { handleRefresh } from "#lib/auth/refreshWorker.ts";

const worker = self as unknown as ServiceWorkerGlobalScope;
worker.addEventListener("activate", (event) => event.waitUntil(worker.clients.claim()));
worker.addEventListener("message", handleRefresh);
