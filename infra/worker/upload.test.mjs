// Run from the repository root: node --test infra/worker/upload.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { crc32, deflateSync } from "node:zlib";
import worker from "./worker.js";
import { cleanPng, isGameShape } from "./upload.mjs";

const URL_ = "https://rehearsal-automation.tia.run/upload";

function chunk(type, data) {
  const body = Buffer.concat([Buffer.from(type), Buffer.from(data)]);
  const out = Buffer.alloc(body.length + 8);
  out.writeUInt32BE(data.length);
  body.copy(out, 4);
  out.writeUInt32BE(crc32(body), body.length + 4);
  return out;
}

function png(width, height, extra = [], tail = "") {
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width);
  head.writeUInt32BE(height, 4);
  head.set([8, 0, 0, 0, 0], 8);
  const data = deflateSync(Buffer.alloc((width + 1) * height));
  const signature = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  return Buffer.concat([signature, chunk("IHDR", head), ...extra, chunk("IDAT", data), chunk("IEND", ""), Buffer.from(tail)]);
}

function fakeEnv() {
  const limits = new Map();
  const images = new Map();
  return {
    limits,
    images,
    HASH_SALT: "salt",
    HISTORY: {
      list: async ({ prefix }) => ({ keys: [...limits.keys()].filter((k) => k.startsWith(prefix)).map((name) => ({ name })) }),
      put: async (key, value, options) => limits.set(key, options),
    },
    UPLOADS: {
      head: async (key) => images.get(key) || null,
      put: async (key, value, options) => images.set(key, { value, options }),
    },
  };
}

function post(env, body, headers = {}) {
  const request = new Request(URL_, {
    method: "POST",
    body,
    headers: { "Content-Length": String(body.length), "CF-Connecting-IP": "192.0.2.1", ...headers },
  });
  return worker.fetch(request, env, { waitUntil() {} });
}

test("a start page is stored under its hash, with its size and without its sender", async () => {
  const env = fakeEnv();
  const res = await post(env, png(541, 961));
  assert.equal(res.status, 200);
  assert.deepEqual(await res.json(), { ok: true });
  const [[key, { options }]] = env.images;
  assert.match(key, /^start-page\/\d{4}-\d\d-\d\d\/[0-9a-f]{64}\.png$/);
  assert.deepEqual(options.customMetadata, { width: "541", height: "961" });
  const [[limitKey, limitOptions]] = env.limits;
  assert.doesNotMatch(limitKey + key + JSON.stringify(options), /192\.0\.2\.1/);
  assert.ok(limitOptions.expirationTtl > 0);
});

test("metadata and trailing bytes are not stored", async () => {
  const env = fakeEnv();
  await post(env, png(720, 1280, [chunk("tEXt", "Author\0someone"), chunk("ABCD", "someone")], "hidden"));
  const [{ value }] = env.images.values();
  assert.deepEqual(Buffer.from(value), png(720, 1280));
});

test("anything but a whole game-shaped PNG is refused", async () => {
  const whole = png(720, 1280);
  for (const body of [Buffer.from("<html>"), whole.subarray(0, -20), png(1280, 720), png(90, 160)]) {
    const env = fakeEnv();
    assert.equal((await post(env, body)).status, 400);
    assert.equal(env.images.size, 0);
  }
  assert.equal(cleanPng(Buffer.alloc(0)), null);
  const oddHeader = png(720, 1280);
  oddHeader[25] = 7; // no such colour type
  assert.equal(cleanPng(oddHeader), null);
  assert.equal(cleanPng(png(720, 1280, [chunk("PLTE", Buffer.alloc(771))])), null);
  assert.equal(cleanPng(png(720, 1280, [chunk("IHDR", "someone")])), null);
  assert.equal(cleanPng(png(720, 1280, [chunk("PLTE", Buffer.alloc(3)), chunk("PLTE", Buffer.alloc(3))])), null);
  for (const [width, height] of [[720, 1280], [721, 1281], [540, 960], [1440, 2560]]) assert.ok(isGameShape({ width, height }));
});

test("one sender's limit does not stop another; the day's total stops everyone", async () => {
  const env = fakeEnv();
  for (let i = 0; i < 20; i++) assert.equal((await post(env, png(700 + i, Math.round(((700 + i) * 16) / 9)))).status, 200);
  assert.equal((await post(env, png(720, 1281))).status, 429);
  assert.equal((await post(env, png(720, 1281), { "CF-Connecting-IP": "192.0.2.2" })).status, 200);
  const day = [...env.limits.keys()][0].split("/")[1];
  while (env.limits.size < 399) env.limits.set(`up/${day}/other/${env.limits.size}`, {});
  assert.equal((await post(env, png(721, 1282), { "CF-Connecting-IP": "192.0.2.3" })).status, 200);
  assert.equal((await post(env, png(720, 1282), { "CF-Connecting-IP": "192.0.2.3" })).status, 429);
  assert.equal(env.images.size, 22);
});

test("an image sent again is accepted without another write", async () => {
  const env = fakeEnv();
  let writes = 0;
  for (const store of [env.HISTORY, env.UPLOADS]) {
    const put = store.put;
    store.put = (...args) => (writes++, put(...args));
  }
  for (let i = 0; i < 3; i++) assert.equal((await post(env, png(720, 1280))).status, 200);
  assert.equal(writes, 2);
  assert.equal((await post(env, png(720, 1280), { "CF-Connecting-IP": "192.0.2.2" })).status, 200);
  assert.equal(writes, 4);
});

test("an image whose storing failed can be sent again", async () => {
  const env = fakeEnv();
  const put = env.UPLOADS.put;
  env.UPLOADS.put = async () => {
    throw new Error("storage down");
  };
  assert.equal((await post(env, png(720, 1280))).status, 502);
  env.UPLOADS.put = put;
  assert.equal((await post(env, png(720, 1280))).status, 200);
  assert.equal(env.images.size, 1);
  assert.equal(env.limits.size, 1);
});

test("too large, other sites and a missing binding are refused", async () => {
  const env = fakeEnv();
  assert.equal((await post(env, png(720, 1280), { "Content-Length": "99999999" })).status, 413);
  assert.equal((await post(env, Buffer.alloc(12 * 1024 * 1024 + 1), { "Content-Length": "10" })).status, 413);
  assert.equal((await post(env, png(720, 1280), { "Sec-Fetch-Site": "cross-site" })).status, 403);
  assert.equal(env.images.size, 0);
  assert.equal((await post({ ...env, HISTORY: undefined }, png(720, 1280))).status, 502);
});

test("the page is served, and other methods are not", async () => {
  const get = (method) => worker.fetch(new Request(URL_, { method }), {}, { waitUntil() {} });
  const res = await get("GET");
  assert.match(res.headers.get("content-type"), /text\/html/);
  assert.match(await res.text(), /start_page\.png/);
  assert.equal((await get("DELETE")).status, 405);
});
