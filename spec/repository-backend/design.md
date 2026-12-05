# Design Doc: Repository Backend

リモートリポジトリ対応（[../remote-repository/feature.md](../remote-repository/feature.md)）の下準備として、GUI から git2 を直接使っている部分を `RepositoryBackend` トレイトの向こうに追い出す。
この段階ではユーザーから見える挙動を変えない。

## Overview

今は `RepositoryManager::open()` が `git2::Repository` を返し、ウィンドウやダイアログのコードがそれを直接操作している。

- `repository_manager.open()` の呼び出しは約20か所ある（history_window、commit_window、push_dialog、branch_menu、branch_context_menu、railway、diff/differ など）。
- GUI のコードが作業ツリーのファイルを `std::fs` で直接触っている箇所がある（commit_window のリバートやステージ、differ の未追跡ファイル、branch の `commondir`）。
- バックグラウンドの処理（`DiffJob`、`SwitchBranchOperation`、fetch / pull / push）は、`Repository` が `Send` でないので、パスをスレッドに渡してそこで開き直している。

方針は次のとおり。

1. git に関わる処理を「入力も出力も plain なデータ」の操作の集まりにまとめ、`RepositoryBackend` トレイトとして定義する。
2. 今の実装をそのまま `LocalBackend` に移す。
3. GUI はトレイトオブジェクト（`Arc<dyn RepositoryBackend>`）だけを持つ。
4. git2 と GUI を分けるために、Cargo workspace でクレートを分割する。

`branch.rs`、`branch_tree.rs`、`remote_operation.rs`、`work_tree_status.rs`、`diff/*` の多くはすでに `&Repository` を受け取って plain なデータを返す関数になっている。そのため、作業の大半は呼び出し側を付け替えることになる。

## Proposed Design

### UI Design

変更しない。

### Application Design

#### クレート構成

```
metal-git/            (workspace root)
├── core/   metal-git-core   git2, serde。GTK に依存しない
│   ├── backend.rs        RepositoryBackend トレイトと共通の型
│   ├── local.rs          LocalBackend
│   ├── railway/          履歴の収集（walk）とレーン割り当て（layout）
│   ├── branch.rs, branch_tree.rs, remote_operation.rs, work_tree_status.rs
│   └── diff/             model, from_git, context, commit, emphasis
├── agent/  metal-git-agent  （remote-repository で追加）
└── app/    metal-git        gtk4, syntect。今のバイナリ
    └── diff/syntax.rs, diff_view/, *_window.rs, *_dialog.rs, *_operation.rs ...
```

- 構文ハイライト（syntect）は表示の仕事なので app に残す。
- `background_task`、`long_running_operation`、`*_operation.rs` は GLib に依存しているので app に残す。
- core を GTK なしでビルドできることが、エージェントを作る前提になる。
- 既存の `tests/` は対象モジュールに合わせて core と app に振り分ける。

#### RepositoryBackend

```rust
pub trait RepositoryBackend: Send + Sync {
    // リポジトリ
    fn info(&self) -> Result<RepositoryInfo, Error>;          // workdir, is_bare, head の表示名
    // 履歴
    fn walk_history(&self, scope: &HistoryScope) -> Result<Vec<HistoryEntry>, Error>;
    fn commit_detail(&self, oid: Oid) -> Result<CommitDetail, Error>;
    // ブランチ
    fn branch_tree(&self) -> Result<Vec<BranchTreeNode>, Error>;
    fn recent_branches(&self, limit: usize) -> Result<Vec<String>, Error>;
    fn branch_candidates(&self, oid: Oid) -> Result<Vec<BranchCandidate>, Error>;
    fn switch_branch(&self, candidate: &BranchCandidate) -> Result<String, Error>;
    // 作業ツリーとコミット
    fn changed_files(&self) -> Result<Vec<StatusItem>, Error>;
    fn count_changes(&self) -> Result<ChangeCounts, Error>;
    fn stage(&self, paths: &[String]) -> Result<(), Error>;
    fn unstage(&self, paths: &[String]) -> Result<(), Error>;
    fn revert(&self, paths: &[String]) -> Result<(), Error>;
    fn head_message(&self) -> Result<String, Error>;
    fn commit(&self, message: &str, amend: bool) -> Result<Oid, Error>;
    // diff
    fn diff_files(&self, target: &DiffTarget, settings: DiffSettings,
                  cancel: &AtomicBool) -> Result<Vec<FileDiff>, Error>;
    fn commit_file_list(&self, oid: Oid) -> Result<ListCommitDiffResult, Error>;
    fn old_content(&self, file: &FileDiff) -> Result<Vec<String>, Error>;
    // リモート
    fn push_button_state(&self) -> PushButtonState;
    fn pull_button_state(&self) -> PullButtonState;
    fn push_dialog_state(&self) -> Result<PushDialogState, Error>; // ローカルブランチ、リモート、現在のブランチ
    fn default_push_target(&self, local_branch: &str) -> Result<PushTarget, Error>;
    fn preview_push(&self, target: &PushTarget) -> Result<PushPreview, Error>;
    fn fetch_all(&self, cancel: &AtomicBool,
                 on_progress: &mut dyn FnMut(FetchProgress)) -> Result<FetchSummary, Error>;
    fn pull_fast_forward(&self, cancel: &AtomicBool,
                         on_progress: &mut dyn FnMut(FetchProgress)) -> Result<PullSummary, Error>;
    fn push(&self, request: &PushRequest, cancel: &AtomicBool,
            on_progress: &mut dyn FnMut(PushProgress)) -> Result<PushSummary, Error>;
}
```

- メソッドの粒度は「今の GUI が1回の `open()` でやっていること」に合わせる。後でリモートにしたときに、1回の UI 操作が1回の往復で済むようにするためだ。細かすぎる API（たとえば `head()` と `find_commit()` を別々に呼ぶ形）にはしない。
- `Send + Sync` にして、`Arc` をバックグラウンドスレッドに渡せるようにする。これで `DiffJob` や `SwitchBranchOperation` がパスを渡して開き直していたやり方は、`Arc<dyn RepositoryBackend>` の clone を渡す形に置き換わる。
- 今のキャンセル（`CancelToken::as_flag()`）と進捗のコールバックは、そのまま引数で受け取る。
- 署名は上のスケッチ。名前や細かい型は実装時に今のコードに合わせて決める。

#### LocalBackend

- 作業ディレクトリのパスを持ち、メソッドが呼ばれるたびに `Repository::discover` で開く。今の `RepositoryManager::open()` と同じ挙動になる。
- commit_window や differ にある `std::fs` の処理（リバート時のファイル削除、ステージ時の存在確認、未追跡ファイルの読み込み）も、ここに移す。

#### RepositoryManager

`RepositoryManager` は `Arc<dyn RepositoryBackend>` と表示用の接続ラベルを持つ入れ物に縮める。`open()` は app クレートからは見えなくする。

#### 履歴の収集とレーン割り当てを分ける

今の `railway::collect_tree` は、revwalk をしながら `LineAssigner` でレーンを割り当てている。これを2段に分ける。

1. `walk_history(scope) -> Vec<HistoryEntry>`（バックエンド側）: revwalk の順に `RailwayCommit` と親の oid の一覧を返す。
2. `RailwayGraph::layout(entries) -> RailwayGraph`（core の純粋関数。app から呼ぶ）: 今の `LineAssigner` を使う。

こうすると、リモートで転送するのは「コミットの一覧」だけになる。内部の圧縮表現（snapshots など）をプロトコルに出さずに済み、レイアウトのアルゴリズムを変えてもプロトコルに影響しない。
既存の `railway_equivalence_test` を、分割の前後で結果が同じであることの確認に使う。

### API Design

公開の契約は `RepositoryBackend` トレイトと、その引数・戻り値の型だけになる。

- 引数と戻り値は、git2 の参照型（`Commit<'repo>` など）を含まない、所有権を持つ plain なデータにする。`Oid` は値型なのでそのまま使ってよい。
- 次の段階でプロトコルに載せるので、これらの型には後で `serde::{Serialize, Deserialize}` を付けられる形にしておく（ライフタイムやクロージャ、`Rc` を持たない）。
- `StatusItem` は今 commit_window.rs の中にあるので、core に移して公開する。

### Data Design

永続化するデータはない。上で挙げた戻り値の型を core に集める。

### Error Handling

- エラーの型は今と同じ `git2::Error` のままにする。GUI のエラー表示（`err.message()` を出しているところ）を変えずに済む。
- 次の段階のリモート実装では、`git2::Error::new(code, class, message)` でエラーを組み立て直せば、`ErrorCode::NotFound` などによる分岐も保てる。
- `std::fs` 由来のエラーは、今と同じく `git2::Error::from_str` で包む。

## Alternatives Considered

- **`Repository` をラップした薄い API（git2 の API をほぼそのまま写す）**: 移行は機械的にできるが、リモートでは往復回数が増えて遅くなる。UI 操作の単位でまとめる方を選んだ。
- **async のトレイトにする**: GUI のメインループとの相性は良いが、既存のコードは同期呼び出しと `gio::spawn_blocking` で組まれている。一度に変える量が大きすぎるので、同期のまま `Send + Sync` にして、必要なところでバックグラウンドに出す形にする。
- **クレートを分けず、feature フラグで GTK を切り離す**: 依存関係の取り違えをコンパイラが見つけてくれないので、workspace を分ける方を選んだ。

## Implementation Plan

ユーザーから見た挙動を変えない PR に分けて進める。各段階で `cargo test` が通る状態を保つ。

1. **workspace 化**: core / app に分け、GTK に依存しないモジュールを core に移す。この段階ではコードの中身は変えない。
2. **トレイトと LocalBackend を導入し、history_window を移行**: 履歴（walk / layout の分割を含む）、ブランチツリー、タイトル、ボタンの状態、コミットの詳細。
3. **commit_window を移行**: status、stage / unstage / revert、commit / amend。`std::fs` の処理も LocalBackend に移す。
4. **diff を移行**: `Differ` と `DiffJob` がバックエンドを持つようにする。
5. **ブランチ操作・push dialog・fetch / pull / push を移行**: `*_operation.rs` に渡すものを、パスから `Arc<dyn RepositoryBackend>` に変える。
6. **仕上げ**: `RepositoryManager::open()` を app から見えなくする。

## Verification Strategy

- 既存のテストが変わらずに通ること。必要に応じて、テストを core 側の関数かバックエンドのメソッドを呼ぶ形に書き換える。
- `railway_equivalence_test` で、walk / layout に分けた後も同じグラフになることを確かめる。
- バックエンドの契約テストを用意する。`tests/util` の一時リポジトリに対して `&dyn RepositoryBackend` で各メソッドを呼ぶ形で書いておき、remote-repository でリモート実装にもそのまま流用する。
- app クレートから `git2::Repository` を直接使っている箇所がないことを、grep で確かめる（`Oid` などの値型は除く）。
- 手動で、履歴、diff、コミット、ブランチの切り替え、fetch / pull / push を一通り操作して、挙動が変わっていないことを確かめる。

## Open Questions

- `diff/emphasis.rs`（変更された単語を強調する処理）を core に置くか app に置くか。純粋な処理なので core に置き、エージェントから強調済みの結果を返すこともできる。転送量と GUI 側の CPU のどちらを取るかで決める。
- `HistoryEntry` の日時を、今のように整形済みの文字列で送るか、epoch と offset で送るか。リモートとローカルでタイムゾーンが違う場合の表示をどうするかと合わせて決める。
