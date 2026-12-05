# Design Doc: Remote Repository

前提: [../repository-backend/design.md](../repository-backend/design.md) で、GUI が `RepositoryBackend` トレイト経由でしか git に触らない状態になっていること。
要求は [feature.md](feature.md) にまとめてある。

## Overview

リモートの Linux で、GTK に依存しない `metal-git-agent` を動かす。GUI はそれを子プロセスとして起動し、標準入出力で JSON Lines のメッセージをやり取りする。
GUI 側には、`RepositoryBackend` を実装する `RemoteBackend` を追加する。各メソッドの呼び出しは、エージェントへのリクエストとレスポンスに対応する。
エージェントの中では、`LocalBackend` をそのまま使ってリクエストを処理する。

```
[macOS: metal-git (Homebrew)]                       [Linux: VM / container / server]
 GTK UI
  └ RepositoryManager
      └ Arc<dyn RepositoryBackend>
          └ RemoteBackend ── stdin/stdout ──┐
                                            │  ssh devbox metal-git-agent --stdio
                                            │  limactl shell default metal-git-agent --stdio
                                            └─▶ metal-git-agent
                                                  └ LocalBackend ── git2 ── repo
```

接続経路は「標準入出力が取れるコマンド」として抽象化する。そのため ssh だけでなく、`limactl shell` や `orb`、`docker exec -i` のような VM・コンテナのコマンドもそのまま使える。

## Proposed Design

### UI Design

#### 起動方法

```bash
metal-git                                            # 今と同じ: カレントディレクトリ
metal-git --ssh devbox /home/me/src/app              # ssh で接続
metal-git --via 'limactl shell default' /home/me/src/app
metal-git --via 'orb -m ubuntu' /home/me/src/app
metal-git --via 'docker exec -i dev' /work/app
metal-git --ssh devbox --agent /opt/bin/metal-git-agent /home/me/src/app
```

- パスはリモート側のパスとして扱う。
  - 先頭の `~/` はエージェントがリモートの `$HOME` に展開する。ただし Mac のシェルが先に展開してしまうので、使うときは `'~/src/app'` のようにクォートする必要がある。ヘルプにもそう書く。
  - 相対パスは、エージェントのカレントディレクトリ（ssh ならホームディレクトリ）を基準に解決する。
- `--agent` でエージェントのパスを指定できる。指定しないときは `metal-git-agent` を PATH から探す。非対話の ssh では `~/.cargo/bin` が PATH に入っていないことが多いので、そういう環境向けの逃げ道として用意する。
- GTK の `Application` は今の引数処理と衝突しないように、`HANDLES_COMMAND_LINE` で受けるか、`run_with_args` に GTK 用の引数だけを渡す。

#### 画面

- ウィンドウタイトルの先頭に接続ラベルを付ける。例: `devbox: [main] (/home/me/src/app) - Metal Git`。ラベルは `--ssh` ならホスト名、`--via` ならコマンド文字列。
- それ以外の画面は変えない。
- 接続中（エージェントの起動からハンドシェイクまで）は、ステータスバーに「Connecting to devbox…」と出す。

### Application Design

#### 接続の確立（Transport）

`Transport` は「起動して stdin / stdout / stderr を返すコマンド」を表す。

| 指定 | 実際に起動するコマンド |
|---|---|
| `--ssh <host>` | `ssh -o BatchMode=yes -T <host> <agent> --stdio` |
| `--via <cmd>` | `/bin/sh -c '<cmd> "$@"' sh <agent> --stdio` |

- `BatchMode=yes` を付けて、パスワード入力を待って固まらないようにする。鍵認証か ssh-agent が使えることを前提にする（feature.md の Non-goals を参照）。
- `--via` では、ユーザーのコマンド文字列は `sh` に解釈させ、エージェントのパスと引数は位置引数で渡す。こうすると、エージェントの引数にクォートの問題が起きない。
- stderr は GUI 側のスレッドで読み続けて、直近の数 KB をリングバッファに残す。接続に失敗したときのエラー表示に使う。
- テストでは、エージェントのバイナリを直接起動する `Transport::Command` を使う。

#### RemoteBackend

- 起動時にエージェントのプロセスを起こし、ハンドシェイク（`hello`、その後 `open`）を済ませてから `RepositoryManager` に渡す。ハンドシェイクが終わるまでウィンドウは作らない。
- **writer**: `Mutex<ChildStdin>`。1メッセージを1行で書いて flush する。
- **reader スレッド**: stdout を1行ずつ読み、`id` を見て待っている呼び出し元に結果を渡す。待ち合わせには `Mutex<HashMap<u64, Sender<Message>>>` を使う。
- メソッドの呼び出しはブロッキングにする。新しい id を振ってリクエストを書き、自分の `Receiver` で `result` か `error` が来るまで待つ。途中で `progress` が来たらコールバックに渡す。
- キャンセル: 待っている間、`cancel: &AtomicBool` を短い間隔（100ms 程度）で確かめる。立っていたら `{"cancel": id}` を一度だけ送り、そのまま最終レスポンスを待つ。
- 複数のスレッドから同時に呼ばれてもよい（`Send + Sync`）。メインスレッドの同期呼び出しと、`TaskRunner` のバックグラウンド呼び出しが混ざっても問題ない。
- `Drop` では stdin を閉じる。エージェントは EOF で終了する。一定時間待っても終わらなければ kill する。

#### metal-git-agent

- core にだけ依存する小さなバイナリ。Linux（`x86_64` / `aarch64`、`unknown-linux-gnu` または `musl`）向けにビルドする。
- `--stdio` で起動すると、まず `hello` を出力し、リクエストを1行ずつ読む。
- `open` が来たら `LocalBackend` を作る。パスにリポジトリがなければ、エラーを返して終了する。
- それ以降のリクエストは、1リクエストにつき1スレッドで `LocalBackend` のメソッドを呼ぶ。`LocalBackend` は呼び出しごとに `Repository` を開くので、スレッドの間で状態を共有しない。
- キャンセルは、リクエストごとに `AtomicBool` を持たせて処理する。`progress` はクロージャから stdout の writer（`Mutex`）に書く。
- 各リクエストのスレッドで panic が起きたら `catch_unwind` で捕まえて、`error` として返す。エージェントのプロセスは落とさない。
- stdin が EOF になったら、実行中の処理をキャンセルして終了する。
- ログは stderr に出す。stdout はプロトコル専用にする。

#### macOS と Linux の違いの扱い

- GUI（macOS）はリモートのパスを `PathBuf` に変換せず、`String` のまま運ぶ。区切り文字や大文字小文字の扱い、正規化は、すべてエージェント（Linux）側の解釈に任せる。
- ファイルの内容、パーミッション、シンボリックリンク、改行は、エージェントの中の git2 だけが触る。GUI は diff の結果を表示するだけなので、OS の違いが混ざらない。
- 日時は、リモートのコミットが持つオフセットのまま表示する（今と同じ挙動）。
- macOS の GUI は Homebrew 版のままでよく、エージェントを同梱しない。GUI に増えるのは `RemoteBackend`（標準ライブラリと serde_json）だけで、新しいネイティブ依存はない。

### API Design

#### プロトコル（JSON Lines、UTF-8、1メッセージ1行）

エージェントから GUI へ（接続直後に一度）:
```json
{"hello": {"protocol": 1, "agent_version": "0.7.0"}}
```

GUI からエージェントへのリクエスト:
```json
{"id": 1, "method": "open", "params": {"path": "/home/me/src/app"}}
{"id": 2, "method": "walk_history", "params": {"scope": "AllBranches"}}
{"id": 3, "method": "fetch_all", "params": {}}
{"cancel": 3}
```

エージェントから GUI へ:
```json
{"id": 1, "result": {"workdir": "/home/me/src/app", "is_bare": false, "head_label": "main"}}
{"id": 3, "progress": {"received_objects": 120, "total_objects": 800, "received_bytes": 40960}}
{"id": 3, "error": {"code": -7, "class": 12, "message": "operation was cancelled"}}
```

- `method` は `RepositoryBackend` のメソッド名と1対1に対応させる。`params` と `result` は、そのメソッドの引数と戻り値の型を serde でシリアライズしたものにする。
- `Oid` は 40 桁の16進文字列にする。`#[serde(with = ...)]` のヘルパーを core に置く。
- 文字列にできないバイト列（UTF-8 でないファイルの内容など）を送る必要が出たら、そのフィールドだけ base64 にする。今の `FileDiff` や `old_content` は `String` 前提なので、最初は今の挙動（lossy な変換）をそのまま送る。
- `protocol` は整数1つ。互換性のない変更をしたら増やす。後方互換のあるフィールド追加では増やさず、受け取る側は知らないフィールドを無視する（serde のデフォルトの挙動）。
- `open` は最初に一度だけ呼ぶ。それより前に他のメソッドが来たり、`open` が二度来たりしたら、エラーを返す。

#### コマンドライン

- `metal-git [--ssh <host> | --via <command>] [--agent <path>] [<remote-path>]`
- `metal-git-agent --stdio`、`metal-git-agent --version`

### Data Design

永続化するデータはない。プロトコルに載る型は、repository-backend で core に集めた戻り値の型そのもの。
`RailwayGraph` は送らず、`Vec<HistoryEntry>` を送る。GUI 側で `RailwayGraph::layout` を呼ぶ。

### Error Handling

| 状況 | 検出の仕方 | 表示 | その後 |
|---|---|---|---|
| ssh やコマンドが起動できない / すぐ終了する | `hello` の前に EOF か非 0 の終了 | 実行したコマンドと stderr の末尾をダイアログに出す | アプリ終了 |
| エージェントが見つからない | 終了コード 127、または stderr の "not found" | 「リモートに metal-git-agent が見つかりません」と出し、インストール方法と `--agent` を案内する | アプリ終了 |
| プロトコルの不一致 | `hello.protocol` が違う | GUI とエージェントのバージョンを並べて、更新するよう案内する | アプリ終了 |
| リポジトリがない | `open` が error を返す | git2 のメッセージとリモートのパスを出す | アプリ終了 |
| git の操作が失敗した | `error` のレスポンス | 今と同じエラー表示。`git2::Error::new(code, class, message)` で組み立て直すので、`NotFound` などによる分岐も今と同じく動く | 続行 |
| 途中で切断された | reader が EOF / IO エラー | 待っている呼び出しにはすべて `ErrorClass::Net` のエラーを返す。ステータスバーに「Disconnected from devbox」と出し、1回だけダイアログで開き直すよう案内する | 以降の呼び出しはすぐエラーを返す |
| エージェント内の panic | `catch_unwind` | 1リクエストのエラーとして扱う | 続行 |

- 再接続は Non-goal。切断後のウィンドウは、閉じることだけができればよい。
- ハングへの備え（途中で応答がなくなる場合）として、呼び出しにタイムアウトは付けない。fetch や push は長くかかることがあるからだ。代わりに ssh の `ServerAliveInterval` などで経路の死活を検出してもらう。メインスレッドで呼んでいる処理への影響は、Open Questions で扱う。

## Alternatives Considered

- **X11 転送 / Waypipe**: アプリの変更はいらない。しかし macOS では Waypipe が使えず、XQuartz と GTK4 の組み合わせは重い。
- **sshfs などでマウントしてローカルで開く**: libgit2 の stat が多く、遅すぎる。
- **リモートで `git` CLI を実行して出力をパースする**: エージェントを入れなくて済む。しかし git2 で書いた処理を CLI のパースで二重に実装することになり、diff のモデルや railway に必要な情報を揃えるのも大変。
- **エージェントを Mac から自動で送り込む**（VS Code Remote 方式）: 体験は良いが、Homebrew の formula に Linux 向けバイナリを同梱する仕組みと、アーキテクチャの判定（`uname -sm`）が必要になる。最初は手で入れてもらい、後で追加できるように `--agent` と `hello` のバージョン確認だけを先に用意する。
- **バイナリのシリアライズ（bincode など）や gRPC**: 速いが、デバッグのしやすさ（`metal-git-agent --stdio` を手で叩ける）と依存の少なさを優先して、JSON Lines を選んだ。転送量が問題になったら、`protocol` を上げて切り替えればよい。
- **GUI 側でレーン割り当て済みの `RailwayGraph` をエージェントから受け取る**: 内部表現がプロトコルに漏れるので、`HistoryEntry` の列にした。

## Implementation Plan

repository-backend の完了が前提。

1. **serde の導入**: core の境界の型に `Serialize` / `Deserialize` を付け、`Oid` 用のヘルパーを追加する。往復させても値が変わらないことを確かめるユニットテストを書く。
2. **protocol モジュール（core）**: メッセージの型、method とトレイトメソッドの対応（ディスパッチ関数）、`hello` / `open` のハンドシェイクを書く。
3. **metal-git-agent**: stdio ループ、リクエストごとのスレッド、キャンセル、progress、panic の捕捉。Linux でのインストール手順（`cargo install --path agent`、または `cargo deb -p metal-git-agent`）を README に書く。
4. **RemoteBackend と Transport（app）**: エージェントのバイナリを直接起動するテストで、契約テストを通す。
5. **コマンドライン、ウィンドウタイトル、エラーダイアログ**: `--ssh` / `--via` / `--agent` を追加する。
6. **Mac での手動確認**: Homebrew 版のビルドに `RemoteBackend` が入っていること、Lima か OrbStack の VM と SSH 先の両方で動くことを確かめる。README に使い方を書く。

## Verification Strategy

- **契約テスト**: repository-backend で作ったバックエンドの契約テストを、`LocalBackend` と「エージェントのバイナリを子プロセスで起動した `RemoteBackend`」の両方で実行する。fetch / pull / push は、既存の `tests/` にある、ローカルの bare リポジトリをリモートに見立てるテストをそのまま使う。
- **プロトコルのテスト**: シリアライズの往復、未知のフィールドを無視すること、`hello` のバージョン不一致、`open` の前の呼び出し、キャンセル、エージェントの stdin の EOF による終了。
- **障害注入**: 途中でエージェントを kill したときに、待っている呼び出しがすべて Net エラーで戻り、ハングしないこと。
- **手動確認（AC1〜AC6）**: Mac（Homebrew 版）から、Lima / OrbStack 内と SSH 先のリポジトリで、R2 の操作を一通り行う。大きなリポジトリ（数万コミット）で、ローカルと履歴表示の時間を比べる。

## Open Questions

- **メインスレッドの同期呼び出し**: 今は履歴の読み込み、タイトル、ボタンの状態、ブランチツリー、コミットの詳細、commit_window の操作が、メインスレッドから同期的に呼ばれている。Mac 上の VM ならレイテンシは 1ms 程度なので許容できる見込みだが、SSH 先が遠いときや経路が詰まったときには UI が固まる。リモート対応の前にこれらを `TaskRunner` 経由にするか、リモート対応を出した後に順次移すか。
- **エージェントの自動配布**: 自動で送り込むかどうか、送り込むならバイナリをどこから持ってくるか（Homebrew の formula への同梱か、GitHub Releases からのダウンロードか）。
- **ファイル変更の監視**: 将来、作業ツリーの変更を監視して自動で更新するようにするなら、監視はエージェント側（inotify）で行い、通知メッセージを追加する必要がある。今は監視の機能がないので対象外。
- **日時の表示**: `HistoryEntry` の日時の形式。repository-backend の Open Questions と合わせて決める。
