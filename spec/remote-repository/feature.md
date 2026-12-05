# Feature Brief: Remote Repository

## Context

Metal Git は起動したカレントディレクトリのリポジトリを、git2 (libgit2) で直接開いて表示する。
作者は macOS で Homebrew 版の Metal Git を使っているが、開発の作業ツリーは Mac 上の Linux（Lima / OrbStack / UTM などの VM やコンテナ）や SSH 先のサーバーにあることが多い。

今それらを見るには、次のどちらかしかない。

- リモートで GUI を動かして画面を転送する（X11 転送）。macOS では XQuartz が必要で、GTK4 の描画は重い。Waypipe は Mac 側に Wayland がないので使えない。
- sshfs などでファイルシステムをマウントする。libgit2 は status のたびに全ファイルを stat するので、往復が積み重なってとても遅い。

Claude Desktop や VS Code Remote は、手元の UI とリモートで動く小さなエージェントを SSH の標準入出力でつないでいる。Metal Git でも同じ形を取りたい。

## Objectives

- Mac で動く Metal Git の GUI から、SSH 先や Linux VM 内のリポジトリを、ローカルとほぼ同じ操作感で見て操作できるようにする。
- git の処理はリポジトリがあるマシンで実行し、ネットワークには結果だけを流す。ファイルシステムをネットワーク越しにたどらない。
- ローカルで使うときの挙動と性能は変えない。

## Target Scenarios

- **Mac + Linux VM**: Homebrew で入れた `metal-git` を Mac で起動し、Lima / OrbStack の VM 内 `/home/me/src/app` のリポジトリを開く。履歴を見て、diff を確認し、ステージしてコミットし、push する。
- **Mac + SSH 先のサーバー**: `~/.ssh/config` に登録した `devbox` 上のリポジトリを同じように開く。
- **Linux + Linux**: Linux デスクトップ上の Metal Git から、別の Linux マシンのリポジトリを開く（同じ仕組みでそのまま動く）。

ユーザーは次の手順で使う。

1. リモートの Linux に `metal-git-agent` を一度だけ入れる。
2. Mac のターミナルで `metal-git --ssh devbox /home/me/src/app` か `metal-git --via 'limactl shell default' /home/me/src/app` を実行する。

## Requirements

- R1: 起動オプションで「接続方法」と「リモートのリポジトリのパス」を指定してリポジトリを開ける。
  - `--ssh <host>`: `ssh` コマンドで接続する。`~/.ssh/config` の設定がそのまま使われる。
  - `--via <command>`: 任意のコマンドを前に付けて接続する（`limactl shell <vm>`、`orb -m <machine>`、`docker exec -i <container>` など）。
- R2: リモートのリポジトリでも、今ローカルでできる操作がすべてできる。履歴グラフ、ブランチツリー、コミットの詳細と diff、作業ツリーと index の diff、ステージ・アンステージ・リバート、コミット・amend、ブランチの切り替え、fetch・pull・push（進捗表示とキャンセルを含む）。
- R3: ウィンドウタイトルに、接続先（ホスト名か `--via` のコマンド）とリモートのパスを出し、ローカルのウィンドウと区別できるようにする。
- R4: 接続の失敗、エージェントが見つからない、エージェントのバージョン不一致、途中切断のときは、原因と対処が分かるエラーを表示する。
- R5: オプションなしで起動したときは、今と同じくカレントディレクトリのリポジトリを開く。

## Business Rules

- git の操作（読み取りも書き込みも）はすべてエージェント側で行う。GUI がリモートのファイルを直接読み書きすることはない。
- コミットの署名者（user.name / user.email）、fetch / push の認証情報、credential helper は、リモート側の git 設定と環境のものを使う。SSH 鍵は、リモートに置くか ssh-agent の転送で渡す。
- GUI とエージェントのプロトコルバージョンは一致していなければならない。一致しないときは接続しない。
- 1プロセス（1ウィンドウ群）は1リポジトリだけを扱う。今の「起動ごとに1リポジトリ」という形を保つ。
- アプリの設定（`app_settings`）は GUI 側のマシンのものを使う。

## Non-goals

- エージェントの自動配布（Mac からリモートへのアップロード）。最初はリモートに手で入れる前提にする。
- GUI 上の接続先選択画面や、接続先の履歴管理。
- 切断後の自動再接続。切れたら開き直してもらう。
- SSH のパスワード入力やホスト鍵確認のダイアログ。鍵認証または ssh-agent が使える前提にする。
- Windows や macOS をエージェント側にすること（エージェントは Linux 向けだけ）。
- 1ウィンドウで複数のリポジトリを開くこと。

## Acceptance Criteria

- AC1: Mac 上の Homebrew 版 `metal-git` から、`--ssh` と `--via 'limactl shell <vm>'`（または OrbStack 相当）の両方で、Linux 内のリポジトリを開いて R2 の操作をすべて実行できる。
- AC2: リモートで行ったコミットや push の結果が、リモートで `git log` / `git status` を見たときと一致する。
- AC3: 同じリポジトリに対して、ローカルバックエンドとリモートバックエンドが同じ結果を返すことを、自動テストで確かめている。
- AC4: エージェントが入っていない、パスにリポジトリがない、プロトコルバージョンが違う、という3つのケースで、それぞれ区別できるエラーメッセージが表示される。
- AC5: オプションなしの起動で、今の挙動と既存のテストが変わらない。
- AC6: 数万コミットのリポジトリで、Linux VM 越しの履歴表示がローカル表示と比べて体感上大きく遅くならない（目安は2倍以内）。

## Open Questions

- エージェントの配布方法。最初は Linux 上で `cargo install` か `.deb` で入れてもらう。Homebrew の formula に Linux 向けバイナリを同梱して自動で送り込むかどうかは、後で判断する。
- 今は一部の読み込み（履歴やタイトル、ボタンの状態など）がメインスレッドで同期的に走っている。リモートでは遅延やハングの影響が直接 UI に出るので、これをリモート対応のリリース前にバックグラウンドへ移すかどうか（design.md の Open Questions を参照）。
