# gakumas-rehearsal-automation

学園アイドルマスター (gakumas.exe) のクライアント領域をキャプチャするスクリーンショットツール。リハーサル自動化機能付き。

## 機能

- **ホットキー**: `Ctrl+Shift+S` でスクリーンショットを撮影
- **自動化**: `Ctrl+Shift+A` でリハーサル自動周回、`Ctrl+Shift+Q` で中止
- **OCR内蔵**: スコア読み取り用の専用モデルを実行ファイルに内蔵（追加のインストールや展開は不要）
- **クライアント領域のみ**: タイトルバーやウィンドウ枠を除いたゲーム画面のみをキャプチャ
- **システムトレイ**: トレイアイコンから右クリックで各種操作可能
- **Windows Graphics Capture**: 高性能なキャプチャAPI使用（Windows 10 1803以降対応）

## 使い方

1. ダウンロードした ZIP をすべて展開し、展開先の `gakumas-rehearsal-automation.exe` を起動（管理者権限が必要）。ZIP の中から直接起動したり、exe だけを別の場所に移動したりすると、`resources/` の画像を読み込めず、自動実行は開始されません
2. システムトレイにアイコンが表示される
3. ゲームを起動した状態で `Ctrl+Shift+S` を押す
4. `screenshots/` フォルダに `gakumas_YYYYMMDD_HHMMSS.png` として保存される
5. 終了するにはトレイアイコンを右クリック → Exit

画面上部の「設定」タブで、自動実行の待ち時間（読み込み待ちタイムアウト、結果画面待ちタイムアウト、結果撮影までの待ち時間、クリック再試行回数）を変更できます。「保存」を押すと `config.json` に保存され、次回の開始・続行・追加実行から適用されます（実行中は変更できません）。同じ値は `config.json` を直接編集しても変更できます。

## フォルダ構成

```
gakumas-rehearsal-automation/
├── gakumas-rehearsal-automation.exe  # 実行ファイル（OCRモデル内蔵）
├── config.json             # 設定ファイル
├── logs/                   # ログファイル
├── screenshots/            # スクリーンショット保存先
├── resources/
│   └── template/
│       └── rehearsal/      # リハーサル用リファレンス画像
└── output/                 # 自動実行のセッション（結果CSV、スクリーンショット、グラフ）
```

以前のバージョンから更新した場合、`tesseract/` フォルダはもう使われないため手動で削除して構いません。

## ビルド方法

```powershell
cargo build --release
```

リリースパッケージの作成:
```powershell
powershell -ExecutionPolicy Bypass -File scripts/package-release.ps1
```

出力: `release/gakumas-rehearsal-automation/`

## 動作要件

- Windows 10 バージョン 1803 以降
- 管理者権限（SendInput使用のため）
- gakumas.exe が起動していること

## ログ

動作ログは `logs/gakumas_screenshot.log` に出力されます。

---

# English

Screenshot tool for capturing the client area of Gakuen iDOLM@STER (gakumas.exe). Includes rehearsal automation features.

## Features

- **Hotkey**: Press `Ctrl+Shift+S` to take a screenshot
- **Automation**: Press `Ctrl+Shift+A` to start rehearsal automation, `Ctrl+Shift+Q` to abort
- **Built-in OCR**: project-trained score-reading models are embedded in the executable (nothing to install or extract)
- **Client area only**: Captures only the game screen, excluding title bar and window borders
- **System tray**: Access various functions via right-click menu on tray icon
- **Windows Graphics Capture**: Uses high-performance capture API (Windows 10 1803+)

## Usage

1. Extract the whole downloaded ZIP, then run `gakumas-rehearsal-automation.exe` from the extracted folder (requires administrator privileges). Started from inside the ZIP, or with only the exe moved elsewhere, the app cannot load the images in `resources/` and refuses to start automation
2. An icon appears in the system tray
3. With the game running, press `Ctrl+Shift+S`
4. Screenshot is saved as `gakumas_YYYYMMDD_HHMMSS.png` in the `screenshots/` folder
5. To exit, right-click the tray icon → Exit

The 設定 (Settings) tab at the top of the window edits the automation wait times: the loading-wait timeout, the result-page timeout, the pause before the result screenshot, and the click retry count. 保存 (Save) writes them to `config.json`; they apply from the next start/continue/extend (the controls are disabled while a series runs). The same values can also be edited directly in `config.json`.

## Folder Structure

```
gakumas-rehearsal-automation/
├── gakumas-rehearsal-automation.exe  # Executable (OCR models embedded)
├── config.json             # Configuration file
├── logs/                   # Log files
├── screenshots/            # Screenshot output
├── resources/
│   └── template/
│       └── rehearsal/      # Rehearsal reference images
└── output/                 # Automation sessions (result CSVs, screenshots, charts)
```

If you updated from an earlier version, the `tesseract/` folder is no longer used and may be deleted by hand.

## Build

```powershell
cargo build --release
```

Create release package:
```powershell
powershell -ExecutionPolicy Bypass -File scripts/package-release.ps1
```

Output: `release/gakumas-rehearsal-automation/`

## Requirements

- Windows 10 version 1803 or later
- Administrator privileges (required for SendInput)
- gakumas.exe must be running

## Logs

Operation logs are written to `logs/gakumas_screenshot.log`.
