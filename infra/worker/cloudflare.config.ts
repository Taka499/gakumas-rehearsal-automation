import { bindings, defineConfig, triggers } from "cf/config";

// The Worker behind rehearsal-automation.tia.run. Deploy steps: README.md.

// The project's Cloudflare account, the one that holds tia.run. Not a secret (it
// appears in dashboard URLs). Every `cf` command run in this folder uses it.
const accountId = "1801ac05a148800acad73c761a1da279";

export default defineConfig({
  accountId,
  worker: {
    name: "tia-run-dist",
    compatibilityDate: "2026-07-01",
    entrypoint: "worker.js",
    // Cloudflare manages the DNS record. Per-app subdomain; the bare tia.run is
    // intentionally unbound. Second-level subdomains (dl.x.tia.run) would NOT be
    // covered by the zone's free Universal SSL: don't add them (docs/adr/0014).
    domains: ["rehearsal-automation.tia.run"],
    // The domain is the only address: no workers.dev one, no preview URLs.
    workersDev: false,
    previewUrls: false,
    triggers: [
      // Nightly rollup at 02:30 UTC (11:30 JST): aggregates yesterday's events into
      // KV, backfilling up to 7 days of missed runs.
      triggers.scheduled({ schedule: "30 2 * * *" }),
    ],
    env: {
      ACCOUNT_ID: bindings.text(accountId),
      // Anonymous usage metrics (docs/adr/0012). Needs a ONE-TIME dashboard enable
      // of Analytics Engine (deploy error 10089 otherwise): Workers -> Analytics Engine.
      METRICS: bindings.analyticsEngineDataset({ name: "dist_metrics" }),
      // Permanent per-day aggregates (raw events expire after ~90 days), written by
      // the nightly rollup and read by scripts/dist_stats.py; also the daily limits.
      HISTORY: bindings.kv({ id: "6bd8c0bf0edc4c22b55624d7eb31c0b0" }),
      // Private bucket for the images sent through /upload (upload.mjs).
      UPLOADS: bindings.r2({ name: "start-page-samples" }),
      // Set with `cf workers secrets update`; a deploy keeps their values.
      HASH_SALT: bindings.secret(), // the daily-rotating IP hash
      CF_ANALYTICS_TOKEN: bindings.secret(), // the rollup: Account Analytics, Read
      FEEDBACK_TOKEN: bindings.secret(), // issues-only PAT (docs/adr/0015)
    },
  },
});
