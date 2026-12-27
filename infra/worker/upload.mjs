// Start-page upload (/upload): a page where a user sends the start_page.png of
// a session, to check how well the app reads it on other window sizes and
// displays. The link is shared by hand; the app does not point to it.
//
// Images go to a private R2 bucket (binding UPLOADS) under
// start-page/<UTC day>/<sha256>.png and are never served back. Nothing about the
// sender is stored with them (per docs/adr/0012): PNG text and other metadata is
// removed, and the daily limit counts keys named after the daily-rotating hash,
// which expire after two days.

import { PAGE } from "./upload_page.mjs";

const MAX_BYTES = 12 * 1024 * 1024;
const PER_SENDER = 20; // images per day and sender
const PER_DAY = 400; // images per day in total: bounds what abuse can store
const LIMIT_TTL = 172800; // seconds

const PNG_SIGNATURE = [137, 80, 78, 71, 13, 10, 26, 10];
/** The only chunks a stored image keeps: size, palette, pixels, end. */
const PICTURE_CHUNKS = ["IHDR", "PLTE", "IDAT", "IEND"];

/**
 * The PNG without its metadata, and its size; null when `bytes` is not a whole
 * PNG. Keeps only the chunks that hold the picture and drops anything after its
 * end. The pixels are not decoded: that costs more CPU time than a request gets
 * on the free plan, and an image that does not decode harms only its sender's own
 * contribution (the page has already refused it, since the browser decodes it).
 */
export function cleanPng(bytes) {
  if (bytes.length < 33 || PNG_SIGNATURE.some((b, i) => bytes[i] !== b)) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const kept = [bytes.subarray(0, 8)];
  let size = null;
  let seen = "";
  for (let at = 8; at + 12 <= bytes.length; ) {
    const end = at + 12 + view.getUint32(at);
    if (end > bytes.length) return null;
    const type = String.fromCharCode(...bytes.subarray(at + 4, at + 8));
    if (size === null) {
      if (type !== "IHDR" || end !== at + 25 || !isHeader(bytes.subarray(at + 16, at + 21))) return null;
      size = { width: view.getUint32(at + 8), height: view.getUint32(at + 12) };
    }
    if (type === "PLTE" && end - at - 12 > 768) return null;
    if (type === "IEND" && end !== at + 12) return null;
    if (PICTURE_CHUNKS.includes(type)) {
      kept.push(bytes.subarray(at, end));
      seen += type;
    }
    // One header, at most one palette, then the pixels.
    if (type === "IEND") return /^IHDR(PLTE)?(IDAT)+IEND$/.test(seen) ? { ...size, png: concat(kept) } : null;
    at = end;
  }
  return null;
}

/** Whether IHDR's five fields after the size are ones the PNG format defines. */
function isHeader([depth, colour, compression, filter, interlace]) {
  return (
    [1, 2, 4, 8, 16].includes(depth) &&
    [0, 2, 3, 4, 6].includes(colour) &&
    compression === 0 &&
    filter === 0 &&
    interlace <= 1
  );
}

function concat(parts) {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

/** Whether a picture has the shape of the game's portrait window (9:16). */
export function isGameShape({ width, height }) {
  return width >= 300 && width <= 2400 && Math.abs((width * 16) / (height * 9) - 1) <= 0.03;
}

function answer(status, error) {
  return new Response(JSON.stringify(error ? { ok: false, error } : { ok: true }) + "\n", {
    status,
    headers: { "content-type": "application/json; charset=utf-8", "cache-control": "no-store" },
  });
}

/** POST /upload: the body is one PNG. `bucket` is the sender's hash for `day`. */
export async function receiveUpload(env, request, day, bucket) {
  // Only our own page sends here; a form on another site cannot.
  const site = request.headers.get("Sec-Fetch-Site");
  if (site && site !== "same-origin") return answer(403, "origin");
  // Without its limits the bucket would be open to anyone.
  if (!env.UPLOADS || !env.HISTORY) return answer(502, "server");

  const declared = Number(request.headers.get("Content-Length") || 0);
  if (!declared) return answer(411, "length");
  if (declared > MAX_BYTES) return answer(413, "size");

  // One key per image, not a counter: KV takes one write per second and key.
  const { keys } = await env.HISTORY.list({ prefix: `up/${day}/` });
  const names = keys.map((k) => k.name);
  const mine = names.filter((name) => name.startsWith(`up/${day}/${bucket}/`)).length;
  if (mine >= PER_SENDER || keys.length >= PER_DAY) return answer(429, "limit");

  const bytes = new Uint8Array(await request.arrayBuffer());
  if (bytes.length > MAX_BYTES) return answer(413, "size");
  const image = cleanPng(bytes);
  if (!image || !isGameShape(image)) return answer(400, "image");

  const digest = await crypto.subtle.digest("SHA-256", image.png);
  const sha = [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
  const limitKey = `up/${day}/${bucket}/${sha.slice(0, 16)}`;
  const imageKey = `start-page/${day}/${sha}.png`;
  // Sent earlier today: counted already, and stored unless that write failed.
  if (!names.includes(limitKey)) await env.HISTORY.put(limitKey, "1", { expirationTtl: LIMIT_TTL });
  else if (await env.UPLOADS.head(imageKey)) return answer(200);
  await env.UPLOADS.put(imageKey, image.png, {
    httpMetadata: { contentType: "image/png", cacheControl: "private, no-cache" },
    customMetadata: { width: String(image.width), height: String(image.height) },
  });
  return answer(200);
}

/** GET /upload. */
export function uploadPage() {
  return new Response(PAGE, {
    headers: {
      "content-type": "text/html; charset=utf-8",
      "cache-control": "no-cache",
      "referrer-policy": "no-referrer",
      "x-content-type-options": "nosniff",
      "content-security-policy":
        "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; " +
        "img-src blob:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
    },
  });
}
