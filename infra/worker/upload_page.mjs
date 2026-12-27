// The page served at GET /upload (see upload.mjs).

export const PAGE = `<!DOCTYPE html>
<html lang="ja">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex">
<title>開始画面の画像を送る</title>
<style>
:root { color-scheme: light dark; --line: light-dark(#8a929e, #6a727e); --accent: light-dark(#0b62d6, #7db4ff);
  --on-accent: light-dark(#fff, #10151c); --bad: light-dark(#b3261e, #ff9d94); --good: light-dark(#17723a, #7fd99a);
  --soft: light-dark(#f3f6fa, #22272f); }
* { box-sizing: border-box; }
body { margin: 0 auto; max-width: 640px; padding: 32px 16px; font: 16px/1.7 system-ui, "Yu Gothic UI", "Hiragino Sans", sans-serif;
  background: light-dark(#fff, #171b21); color: light-dark(#1d2127, #e8ebf0); }
h1 { font-size: 1.4rem; margin: 0 0 16px; }
code { overflow-wrap: anywhere; background: var(--soft); padding: 2px 6px; border-radius: 4px; }
#pick { display: block; position: relative; margin: 20px 0; padding: 32px 16px; text-align: center; font-weight: 600;
  color: var(--accent); border: 2px dashed var(--line); border-radius: 12px; cursor: pointer; }
#pick:hover, #pick.over, #pick:focus-within { border-color: var(--accent); background: var(--soft); }
#files { position: absolute; opacity: 0; width: 1px; height: 1px; }
ul { list-style: none; margin: 0 0 20px; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(120px, 1fr)); gap: 12px; }
li { font-size: .85rem; line-height: 1.4; text-align: center; min-width: 0; }
li img { display: block; width: 100%; aspect-ratio: 9 / 16; object-fit: contain; background: var(--soft); border-radius: 8px;
  margin-bottom: 4px; overflow: hidden; overflow-wrap: anywhere; }
.good { color: var(--good); font-weight: 600; } .bad { color: var(--bad); font-weight: 600; }
button { width: 100%; padding: 14px; font: inherit; font-weight: 600; border: 0; border-radius: 10px; background: var(--accent);
  color: var(--on-accent); cursor: pointer; }
button:hover:enabled { filter: brightness(1.1); } button:disabled { opacity: .45; cursor: default; }
button:focus-visible { outline: 3px solid var(--line); outline-offset: 2px; }
small { display: block; margin-top: 12px; }
</style>
</head>
<body>
<h1>開始画面の画像を送る</h1>
<p>アプリのフォルダー内 <code>output\\（日時）\\start_page.png</code></p>
<label id="pick"><input id="files" type="file" accept="image/png,.png" multiple>＋ 画像を選ぶ</label>
<ul id="list" aria-live="polite"></ul>
<button id="send" type="button" disabled>送信</button>
<small>画像は読み取りの改善だけに使い、公開しません。</small>
<script>
const $ = (id) => document.getElementById(id);
const ERRORS = { size: "12MBを超えています", image: "開始画面のPNGではありません", limit: "本日の上限です。明日お試しください" };
let items = [];
let busy = false;

function refresh() {
  $("send").disabled = busy || !items.some((i) => i.state === "ready");
  $("files").disabled = busy;
}
function mark(item, state, text, tone) {
  item.state = state;
  item.note.textContent = text;
  item.note.className = tone;
}
function choose(files) {
  if (busy || !files.length) return;
  for (const i of items) URL.revokeObjectURL(i.url);
  items = [...files].map((file) => {
    const img = document.createElement("img");
    const item = { file, img, note: document.createElement("span"), url: URL.createObjectURL(file), state: "ready" };
    img.alt = file.name;
    img.onerror = () => {
      if (item.state !== "ready" || !items.includes(item)) return;
      mark(item, "failed", ERRORS.image, "bad");
      refresh();
    };
    img.src = item.url;
    return item;
  });
  $("list").replaceChildren(...items.map((item) => {
    const li = document.createElement("li");
    li.append(item.img, item.note);
    return li;
  }));
  refresh();
}
async function send() {
  busy = true;
  refresh();
  for (const item of items.filter((i) => i.state === "ready")) {
    mark(item, "sending", "送信中…", "");
    let error = "network";
    try {
      const res = await fetch("/upload", { method: "POST", headers: { "content-type": "image/png" }, body: item.file });
      const reply = await res.json();
      error = reply.ok ? "" : reply.error;
    } catch {}
    if (!error) mark(item, "done", "✓ 送信しました", "good");
    else if (ERRORS[error]) mark(item, "failed", ERRORS[error], "bad");
    else mark(item, "ready", "送信できませんでした", "bad"); // can be sent again
  }
  busy = false;
  refresh();
}
$("files").addEventListener("change", (e) => { choose(e.target.files); e.target.value = ""; });
$("send").addEventListener("click", send);
for (const type of ["dragover", "dragleave", "drop"])
  $("pick").addEventListener(type, (e) => {
    e.preventDefault();
    $("pick").classList.toggle("over", type === "dragover");
    if (type === "drop") choose(e.dataTransfer.files);
  });
</script>
</body>
</html>
`;
