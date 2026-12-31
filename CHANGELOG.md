<!--
Format (per docs/EXECPLAN_CHANGELOG_AND_JP_NOTES.md):
- One "## vX.Y.Z — YYYY-MM-DD" section per release, newest first.
- First line under the heading: one-line Japanese summary. It doubles as the
  first paragraph of the GitHub release body (= the in-app update hover hint),
  so it must stand alone and read naturally.
- Then Japanese bullets (user-facing).
- Then a "### English" subsection (for maintainers/agents). The in-app
  更新履歴 window hides everything from "### English" to the next "## ".
- No Unreleased section: entries are written during the release procedure.
-->

# 更新履歴 / Changelog

## v0.14.0 — 2026-12-31

成績カードにサポートボーナスが表示されるようになり、100万を超えるスコアが並んだときの読み取りも改善しました

- 成績カードに、リハーサル開始画面の「サポートボーナス」の値を表示するようにしました。値をはっきり読み取れないときは、代わりに開始画面のその部分の画像を表示します
- 再開や追加実行のときにサポートボーナスが変わっていた場合は、「18.82→18.96%」のように最初と最新の値を表示します
- 100万以上のスコアが隣り合うと、左のスコアの最後の1桁を読み落として「要確認」になることがある問題を改善しました

### English
- Share card: shows the support bonus from the session's start page under the stage and run count. An unclear digit makes the card show that part of the page instead of a guess. If a resumed or extended series has another bonus, the card shows first→latest (#48, #54).
- Score OCR: a stage still flagged after the reading without Auto HDR's brightness is read again with its crops shifted by 2 px, used only when the total confirms it. At 720x1280 the model could drop the last digit of a 7-digit score left of another one. In a 1000-rehearsal session all 7 such stages now read correctly; replay over 6,271 rows: 0 flagged, 0 wrong (#59).

## v0.13.3 — 2026-12-26

成績カードで平均が目立つようになり、Discord に複数枚貼っても平均が隠れなくなりました

- 成績カードの「平均」を、色付きの枠と大きな文字で表示するようにしました。ほかの値と一緒に、スコアの高い順に並びます
- 箱ひげ図の中に、平均の位置を示すひし形（◇）を追加しました。「平均」の文字の前にも同じ印が付きます
- 成績カードを正方形にしました。Discord に複数の画像をまとめて貼ったときに、下の端にあった平均が切れて見えなくなる問題を改善しました
- Q3・中央・Q1 の線が、分布の棒に隠れて途切れて見えることがある問題を修正しました

### English
- Share card: the average is a larger row in a box of the stage's colour, in score order among the other values, instead of the last row under a rule. A white diamond marks it in the box plot and before its name (#46).
- The card with a portrait is 640x640 instead of 640x752, so the nearly square tiles Discord uses for several images no longer cut the average off.
- The histogram's bars are see-through in the same colours, so the lines from the box to Q3, the median and Q1 are unbroken.

## v0.13.2 — 2026-12-25

Windows 10 で、実行中に画面の撮影が止まり、アプリが動かなくなる問題を修正しました

- v0.13.0 と v0.13.1 を Windows 10 で使うと、開始画面やスキップボタンの待機中に撮影が止まり、停止ボタンも Ctrl+Shift+Q も効かなくなることがある問題を修正しました
- 万一撮影が止まった場合も、約10秒（最長でも約20秒）でエラーとして終了し、アプリを再起動せずに操作できるようにしました
- 実行中に Ctrl+Shift+S でスクリーンショットを撮っても、アプリが「応答なし」にならないようにしました

### English
- All capture calls run on one thread, with no `FrameArrived` handler. Since v0.13.0 the handler used the D3D11 device while a capture copied a frame, the likely cause of the captures that never returned on Windows 10 (#41).
- A capture waits at most 10 s for its turn and 10 s for itself, then fails with an error that names the blocked step in the log. Closing a session is left behind after 1 s.
- The screenshot hotkey runs in the background instead of on the window's thread.
- A game stutter no longer reopens the capture session: the wait for a new frame is 1 s instead of 200 ms.

## v0.13.1 — 2026-12-24

HDRディスプレイや、さまざまなウィンドウサイズでも、ボタンの検出とスコアの読み取りができるようになりました

- Windows の HDR（自動 HDR を含む）がオンのときに、撮影した画面が白く飛び、ボタンの検出やスコアの読み取りに失敗する問題を修正しました
- ゲームウィンドウの大きさが標準（720×1280）と違っても、幅450px以上ならスコアを読み取れるようになりました。読み取れなかった結果は抜け落ちず、「要確認」として記録されます
- 「window size kept changing during capture」と表示されて停止することがある問題に対処しました
- ステージ合計を読み取れない場合や、スコアが合計と合わない場合に、確認なしで正常と記録されることがある問題を修正しました。「要確認」として記録されます
- ボタン検出用の画像（exe と同じ場所の `resources` フォルダ）が見つからないときは、実行を始めずに、対処方法を案内します。ZIP の中から直接起動した場合や、exe だけを別の場所に移動した場合に起こります

### English
- HDR displays: captures use 16-bit float frames scaled by the display's SDR white level, instead of clipping under Auto HDR. Buttons are also matched by shape and contrast, and a flagged stage is read again without Auto HDR's brightness boost, used only when the total confirms it (#25).
- Captures of other sizes are rescaled to 720x1280 before OCR (9:16, at least 450 px wide). An unreadable screenshot becomes a `flagged` row, never a missing one (#21).
- When frames differ in size from what Windows reports for the window, the capture session is reopened at the frame's size for up to 2 s. Both sizes are logged, and the error is in Japanese (#34).
- A stage without a usable total, or whose only score contradicts the total, is always `flagged` (#23, #28).
- A run is refused before any click when a button reference image does not load; the message covers both an exe started inside the ZIP and one moved out of its folder (#24, #38).

## v0.13.0 — 2026-12-21

アイドル1人分の成績を画像でコピーできるようになり、スコアの読み取りもより正確に、より速くなりました

- ライブ分布で、アイドルの列をクリックすると、その1人分の成績カード（顔アイコン、箱ひげ図とスコア分布、最大・Q3・中央・Q1・最小・平均、回数 n）が画像としてクリップボードにコピーされます。X や Discord にそのまま貼り付けられます。グラフ全体のコピーは、これまでどおり右クリックです
- ウィンドウの大きさに合わせてグラフが縮み、統計の表（Q3 の行まで）が常にすべて表示されるようになりました。表の各列は、グラフの箱の真下にそろいます
- スコアの読み取りを、汎用OCR（Tesseract）から、このアプリ用に学習した専用モデルに切り替えました。100万を超えるスコアが重なって表示される場合も含めて、より正確に、より速く読み取れます
- 以前のバージョンで作成された `tesseract` フォルダ（約70MB）は使われなくなりました。手動で削除して構いません
- 実行回数が多いとき、画面の撮影がだんだん遅くなっていくのを改善しました
- グラフの文字を、見やすいフォント（LINE Seed JP、IBM Plex Sans）に変更しました
- グラフの顔アイコンが箱の中心から少し左にずれていたのを修正しました

### English
- Live panel: clicking an idol's column (box, portrait or table cells) copies a 640 px share card of that column to the clipboard: portrait, stage, run count, box plot with a histogram of the runs, and the six values by name. A copy mark on each label, a column highlight and a thumbnail of the copied card show it. Right-click still copies the whole figure.
- The live panel no longer scrolls: figure and statistics table are fitted into it together (`live_layout.rs`), and table columns sit under their boxes.
- Score OCR now uses two project-trained CRNNs (score row + stage total) embedded in the exe and run on the CPU with `tract-onnx`, replacing the bundled Tesseract CLI; readings still pass through the total-checksum reconciler. Offline replay over 6,182 rows: 0 flagged and 0 silently wrong (recorded Tesseract results: 186 flagged, 11 silently wrong); live: 1,800 rehearsals with a Tesseract shadow, 2 disagreements, both Tesseract's.
- `resources/tesseract.zip` and its first-run extraction are gone; an existing `tesseract/` folder is unused and may be deleted by hand. Old `config.json` threshold/bonus fields are still accepted and ignored.
- One borderless capture session per series instead of one per capture: offline, 60,000 captures stay at about 15 ms where they used to slow from 17 to 60 ms. A third-party hook in the process (seen with Teruten's `T_Prevent64.dll`) can still slow captures in long runs.
- Charts are drawn with embedded LINE Seed JP and IBM Plex Sans (SIL OFL 1.1) instead of system fonts; portraits and labels are centred under their boxes in the live and combined charts.
- Developer mode now opens the GUI (the legacy tray app needs `legacy_tray: true`), adds a 「ラベル修正を適用」 section on 設定, and records `logs/perf_monitor.csv`.

## v0.12.0 — 2026-09-24

設定タブを追加し、読み込み待ちなどの待ち時間を画面から変更できるようにしました

- 画面上部に「実行」「設定」のタブを追加しました。「設定」タブで、読み込み待ちタイムアウト（開始ボタン・スキップボタンが押せるようになるまで）、結果画面待ちタイムアウト、結果撮影までの待ち時間、クリック再試行回数を変更できます（「保存」を押すと config.json に保存され、次回の開始・続行・追加実行から適用されます）
- 待ち時間がタイムアウトして停止したとき、どの待ち時間を超えたかと、設定タブで延ばせることをメッセージで案内するようになりました

### English
- New header tab strip (実行 / 設定). The 設定 tab edits `loading_timeout_ms`, `result_timeout_ms`, `capture_delay_ms` and `max_click_retries` (timeouts in whole seconds, 5–300; delay 0–5000 ms; retries 0–10) with an explicit 保存 that writes `config.json` first and then updates the in-memory config; controls are disabled while a series runs and changes apply from the next invocation. Saving is refused when `config.json` exists but failed to parse at launch.
- Wait timeouts are now a typed `WaitTimeout`; the state machine renders them as a Japanese status naming the tripped limit and the 設定 field that raises it. Aborts and other errors are unchanged.

## v0.11.0 — 2026-09-21

ライブ分布と結果グラフにアイドルの顔アイコンを表示、編成が変わったセッションの再開を防止

- リハーサル開始画面を各セッションで1回撮影し（start_page.png）、ライブ分布グラフと結果の総合ボックスプロットの列ラベルにアイドルの顔アイコンを表示するようになりました（S1C1 などの表記は小さく残ります）
- 「中断したセッションを再開」の一覧に、各セッションの9人の顔アイコンを表示するようになりました
- 再開・追加実行のとき、ゲームの編成が前回と異なる場合は、クリックを行う前に「編成が前回のセッションと異なります」と表示して停止するようになりました（別の編成で計測する場合は新しいセッションを開始してください）

### English
- Each automation invocation captures the rehearsal start page once (first iteration, before the Start click) and saves it as `<session>/start_page.png`; the nine idol portraits cropped from it (`icon_regions` in config) label the live nine-box figure and the combined box-plot PNG, with the `S1C1` text kept small beneath. Sessions without the file keep text labels.
- Resume picker shows each session's nine-portrait strip.
- Resume/extend compares the fresh start page with the saved one slot by slot (mean |ΔRGB| over a 16×16 downscale, threshold `lineup_match_threshold` = 20); a mismatch stops before any click with 「編成が前回のセッションと異なります」 and restores the session's previous `total` in `run-meta.json`. No override; start a new series instead.

## v0.10.2 — 2026-09-11

結果確認画面の検索フィルターの不具合を修正

- 「結果の確認・修正」画面で、スコア検索に一致した行を編集すると、編集の途中で行が一覧から消えてしまう不具合を修正しました（保存するまで行は表示されたままになります）

### English
- Review window: a row matched by the score search no longer vanishes mid-edit when its cell value is edited away from the query. The filter now also matches the row's saved scores, so a row only leaves the filtered view after a save actually changes the data.

## v0.10.1 — 2026-07-16

ホットキー撮影のクリップボードコピーと、ログファイルの自動整理を追加

- Ctrl+Shift+S で撮影したスクリーンショットが、ファイル保存に加えてクリップボードにもコピーされるようになりました（そのままチャットツールなどに貼り付けられます）
- ログファイル（logs フォルダ）が無制限に増え続けないようになりました（起動時に大きくなりすぎたログを自動で整理します）

### English
- Hotkey screenshot (Ctrl+Shift+S) now also copies the image to the clipboard; the saved file is unchanged.
- Central log lifecycle: rotated at launch when >5 MB (one `.log.1` generation kept); while a session is active, `log()` writes only to `session.log` (no more duplication into the central log — the unbounded-growth cause); log timestamps now include the date.

## v0.10.0 — 2026-07-13

アプリ内からのフィードバック送信と、更新履歴の表示機能を追加

- ヘッダーの「フィードバック」ボタンから、ご意見や不具合の報告をアプリ内から直接送信できるようになりました（バグ報告にはセッションログを添付できます）
- ヘッダーの「更新履歴」ボタンで、これまでのバージョンの変更内容をいつでも確認できるようになりました
- 「結果の確認・修正」画面は、要確認（flagged）の行だけを最初に表示するようになりました

### English
- In-app feedback form: header フィードバック button opens a floating form (message + bug/request/other; bug reveals a session-log picker, newest preselected). POSTs to the tia.run Worker, which creates labeled issues in the private `tia-tools/feedback` repo; log travels inline, tail-truncated to ~60KB; rate-limited 5/day.
- In-app 更新履歴 window: the bilingual repo CHANGELOG.md is embedded into the binary via `include_str!` and rendered Japanese-only in a scrollable window.
- Review window now opens with the flagged-only status filter (repaired rows start hidden).

## v0.9.1 — 2026-07-08

固定ダウンロードリンク、署名付き自動アップデート、匿名利用統計を追加

- 最新版はいつでも https://rehearsal-automation.tia.run/download から入手できます
- アプリ内アップデートは暗号署名で検証されるようになり、改ざんされた更新が配布されることはありません
- ダウンロード数・更新チェック数を匿名で集計するようにしました（日付・バージョン・国のみ。IPアドレスや個人を特定できる情報は保存しません）

### English
- Permanent download URL: https://rehearsal-automation.tia.run/download (302 to the latest zip).
- Updates are minisign-signed; the updater verifies against the public key embedded in the binary before installing (ADR-0013).
- Anonymous usage metrics on the dist Worker: day/event/version/country + daily-rotating salted IP hash, no persistent identifiers (ADR-0012).

## v0.9.0 — 2026-07-07

ワンクリック自動アップデートと、実行中スコア分布のライブ表示を追加

- 起動時に新バージョンを自動チェックし、ヘッダーの通知からワンクリックで更新できるようになりました（`config.json` のキャリブレーションは更新で消えません）
- 実行中に9つのスコア分布（箱ひげ図と統計表）をリアルタイム表示するサイドパネルを追加
- 箱ひげ図やレビュー画面の切り抜き画像を右クリックでクリップボードにコピーできるようになりました
- 未確認（flagged）の行は、確認が済むまで最終グラフ・統計から除外されるようになりました
- OCRのしきい値ぎりぎりの読み取りミスを自動で再試行して修正するようになりました

### English
- One-click auto-update: launch-time check (domain manifest first, GitHub fallback), staged download → sha256 verify → rename-swap install (ADR-0011). First release on the identity-separated dist channel `tia-tools/releases`.
- Live nine-box score-distribution side panel (box plot + Avg/Med/Max/Min/Q1/Q3 table) updating per iteration; seeded from the newest session at launch.
- Right-click-to-copy for GUI images (box plot, review stage crops) with a toast.
- Flagged rows excluded from final charts/stats until verified.
- Score-row multi-threshold OCR retry for knife-edge trailing-digit misreads.
- (The published v0.9.0 release body omitted the live box plot; this entry is the complete record.)

## v0.6.1 — 2026-06-27

バックグラウンドでもスクリーンショットが即座に撮影されるようになりました

- ツールのウィンドウが背面にあっても Ctrl+Shift+S のスクリーンショットが即時に実行されます（Ctrl+Shift+Q の中止も同様）
- 画面上部に利用できるショートカット一覧のヒントを追加

### English
- Ctrl+Shift+S / Ctrl+Shift+Q hotkeys fire immediately while the tool window is unfocused (previously deferred until refocus).
- Shortcut hint line added under the heading.

## v0.6.0 — 2026-06-27

OCR結果をアプリ内で確認・修正できるレビュー画面を追加

- 「結果の確認・修正」ウィンドウで、終了したどの実行結果でもスコアを一覧・編集できます
- 各行の 📷 ボタンで、ステージごとのスクリーンショット切り抜きを編集欄のすぐ下に表示
- 状態別フィルタ（flagged / repaired / ok / manual）と Ctrl+F のスコア検索
- 修正は `results.csv` / `rehearsal_data.csv` に保存され、手動編集として記録されます（`recovery=manual`）
- ステージ合計で確認できる正しいスコアが、ボーナス表示の読み取りミスだけで誤って要確認になることがなくなりました

### English
- OCR result review/edit window: editable score table, inline per-stage crops, per-status filters + live search, saves marked `recovery=manual`.
- Total-confirmed scores are no longer falsely flagged by a misread bonus badge.

## v0.5.1 — 2026-06-22

100万点以上のスコアが重なって表示される場合の復元を強化

- 左のスコアが「0」で終わる場合に重なりが「4」と誤読されるケース、先頭の「1」が二重に読まれるケースも自動復元されるようになりました
- これらは従来も誤った値になることはなく「要確認」扱いでしたが、今後は自動修復されます

### English
- Overlap recovery now reconstructs the "substituted" (0+1 glyph OCRs as 4) and "duplicated" (leading 1 read twice) corruption modes via the total checksum; previously flagged-but-unrecovered.

## v0.5.0 — 2026-06-18

100万点以上のスコアが重なって表示されても正しく読み取れるようになりました

- 隣り合うスコアがどちらも100万点以上のとき、ゲーム画面では右の数字の先頭「1」が左の数字に重なって描画されます。画面上のステージ合計とボーナスを検算に使って本来のスコアを復元します
- 復元できない場合は誤った値を保存せず「要確認（flagged）」として記録し、スクリーンショットと共にログに残します
- `results.csv` に `recovery` 列（`ok` / `repaired` / `flagged`）を追加
- 実際のリハーサル100回で誤検出ゼロを確認済み

### English
- Overlapping-million score recovery: reconstructs colliding ≥1,000,000 adjacent scores using the on-screen `total = c1+c2+c3+bonus` checksum; unverifiable reads are flagged, never silently stored. New `recovery` CSV column.

## v0.4.0 — 2026-06-15

「追加実行」と実行回数のプリセットボタンを追加

- 一連の実行が終わった後、同じフォルダに続けて追加の実行ができるようになりました（回数の連番・CSV・グラフはすべて一つのシリーズとして継続されます）
- 実行回数を 100 / 200 / 500 / 1000 のボタンでワンタップ設定できるようになりました

### English
- 追加実行 (extend): run more iterations into the same finished session folder — numbering continues, CSVs append, charts regenerate over the whole series. Never shown alongside 続行 (resume).
- Preset run-count buttons (100/200/500/1000) under the count inputs.

## v0.3.3 — 2026-06-05

100万点以上のスコアでOCRが失敗する問題を修正

- スコアが7桁（100万点以上）になると隣のスコアと繋がって読み取られ、そのステージ全体のスコアが失われることがありました。数字の区切りを桁区切りパターンで再分割して正しく読み取るようにしました

### English
- 7-digit scores glued to their left neighbor by Tesseract overflowed u32 and dropped the stage; the extractor now re-tokenizes lines with a thousands-group regex (`\d{1,3}(,\d{3})*`), subsuming the old leading-garbage stripping.

## v0.3.2 — 2026-03-21

各実行が約2.4秒速くなり、ボタン検出の誤判定も減りました

- クリックの確認待ちを検出ループに統合し、1回あたり約2.4秒短縮
- ボタン検出は3回連続で一致した場合のみ確定するようになり、誤検出が減少
- ログに絶対パスを出力しないようにしました（プライバシー改善）

### English
- Non-blocking click retry folded into detection polling (~2.4s/iteration saved); 3-consecutive-match confirmation for button detection; logs use relative paths.

## v0.3.1 — 2026-02-07

一番左のスコアが0になることがある問題を修正

- OCRが先頭に混入させるゴミ文字を除去し、さらに切り抜き範囲を調整して区切り線を除外することで、左端のスコアが約1.5%の確率で0になる問題を解消しました

### English
- Leftmost-score dropout (~1.5%) fixed two ways: strip leading non-digit garbage before regex matching, and tighten crop regions to exclude the horizontal divider line (44px → 28px at 720x1280).

## v0.3.0 — 2026-02-07

OCRの精度が約60%から99.2%に向上しました

- スコア行ごとに個別に切り抜いて認識する方式に変更し、ボーナスや合計値などの誤読み取りを排除
- 切り抜き位置は `config.json` の `score_regions` で調整可能（通常は変更不要）

### English
- Per-stage crop→threshold→OCR→extract pipeline (accuracy ~60% → 99.2% over 1000 iterations); `--psm 6` block mode; configurable `score_regions` with sensible defaults.

## v0.2.2 — 2026-02-03

外部ツールで処理しやすい `rehearsal_data.csv` を追加

- 9つのスコアだけをカンマ区切り（ヘッダーなし）で出力する `rehearsal_data.csv` を `results.csv` と併せて生成するようになりました

### English
- Added `rehearsal_data.csv` (9 scores per line, no header) alongside `results.csv`.

## v0.2.1 — 2026-01-30

スキップボタンの検出精度を改善

- 明るさのしきい値の既定値を 95 から 94 に調整しました

### English
- Default `brightness_threshold` 95 → 94 for Skip button detection.

## v0.2.0 — 2026-01-15

完了時の情報表示を充実させ、どの解像度でも動作するようになりました

- 完了時に出力フォルダ名・生成ファイル一覧を表示
- 自動実行中は「⚠ 実行中はマウスを動かさないでください」と警告
- ゲームをどの解像度（1080p、720pなど）で実行してもページ検出が動作するようになりました

### English
- Completion feedback (folder name, generated-files summary), mouse-movement warning during automation, and resolution-independent detection (captured regions resized to reference dimensions before histogram comparison).

## v0.1.0 — 2026-01-12

初回リリース

- Ctrl+Shift+S でゲーム画面のスクリーンショットを撮影（タイトルバー・枠なしのクライアント領域のみ）
- システムトレイに常駐、トレイメニューから終了
- Windows 10 バージョン1803以降が必要

### English
- Initial release: client-area screenshot via Windows Graphics Capture API, Ctrl+Shift+S hotkey, system tray app. Requires Windows 10 1803+.
