# func-grep

[English](README.md) | 日本語

コードベースを検索して、**ヒットした行ではなく、その行を含む関数をまるごと**返す grep です。
関数の範囲は [tree-sitter](https://tree-sitter.github.io/) で構文解析して求めます。
Rust で書かれていて、macOS・Linux・Windows 向けのビルド済みバイナリはツール類なしで使えます。

```console
$ func-grep parse
src/config.py:1-3  load_config  (python function, 1 hit)
1 │ def load_config(path):
2 │     with open(path) as f:
3 │         return parse(f.read())
```

## 対応言語

| 言語 | 拡張子 | 関数として拾うもの |
|---|---|---|
| Python | `.py` `.pyi` | `def` / `async def`(デコレータ込み) |
| JavaScript | `.js` `.mjs` `.cjs` `.jsx` | function 宣言、メソッド、変数・プロパティに代入されたアロー関数 / 関数式 |
| TypeScript | `.ts` `.mts` `.cts` `.tsx` | 同上(namespace も修飾名に入る) |
| Go | `.go` | 関数、メソッド(`Receiver.Method`) |
| Rust | `.rs` | `fn`(`impl` / `trait` / `mod` の中も) |
| Java | `.java` | メソッド、コンストラクタ(本体のあるもの) |
| C / C++ | `.c` `.h` / `.cc` `.cpp` `.cxx` `.hpp` … | 関数定義(class / struct / namespace の中も) |
| Ruby | `.rb` | `def` / `def self.x` |

`.h` は C として扱います。コールバックに渡すだけの無名関数(`arr.map(x => ...)` など)は単独の関数として扱わず、外側の関数のヒットになります。

## インストール

### コマンド 1 つで

```sh
curl -fsSL https://raw.githubusercontent.com/Shun0212/func-grep/main/install.sh | sh
```

最新の [GitHub Release](https://github.com/Shun0212/func-grep/releases) からビルド済みのバイナリを
`~/.local/bin` に入れます。Rust のツール類は不要です。バイナリは macOS(Apple Silicon、Intel)、Linux(x86_64、arm64)、
Windows(リリースページから zip をダウンロード)向けがあります。それ以外の環境やダウンロードに失敗した場合は、
`cargo` でソースからビルドします。もう一度実行すると最新版に更新されます。

設定は環境変数で行います: `FUNC_GREP_VARIANT=binary|source` で方法を選択、`FUNC_GREP_VERSION=v0.1.0` で
バージョンを固定、`FUNC_GREP_INSTALL_DIR` で入れる場所を変更。

リポジトリが非公開のあいだは、この `curl` の URL にはアクセスできません。自分の GitHub の権限で clone してから実行してください。
[GitHub CLI](https://cli.github.com/) にログインしていれば、この方法でもビルド済みのバイナリをダウンロードします:

```sh
git clone https://github.com/Shun0212/func-grep && sh func-grep/install.sh
```

このリポジトリは git のオブジェクト ID に SHA-256 を使っているので、`cargo install --git` では取得できません。
スクリプトは SHA-256 に対応した普通の `git clone` を使います。

### ソースから

Rust のツール類([rustup](https://rustup.rs/))と C コンパイラが必要です(tree-sitter の文法が C で書かれているため)。
macOS では Xcode Command Line Tools(`xcode-select --install`)、Debian/Ubuntu では `build-essential` を入れてください。

```sh
cargo install --path . --locked     # ~/.cargo/bin/func-grep に入る
```

## 使い方

```sh
func-grep PATTERN [PATH ...]
```

PATH を省略するとカレントディレクトリを検索します。git リポジトリ内では `.gitignore` を尊重し、
それ以外では `node_modules` `.venv` `dist` `build` `target` や隠しディレクトリを飛ばします。

| 例 | 意味 |
|---|---|
| `func-grep token` | `token` を含む関数 |
| `func-grep -e cache -e expire` | `cache` と `expire` を**両方**含む関数(AND) |
| `func-grep --any -e cache -e expire` | どちらかを含む関数(OR) |
| `func-grep -E 'retr(y\|ies)' src` | 正規表現、`src/` 以下のみ |
| `func-grep -w id` | 単語単位で一致 |
| `func-grep -n -E '^test_'` | 本体ではなく**関数名**で検索(`Class.method` 形式の修飾名にも一致) |
| `func-grep -d Retry` | 関数の直前にあるドキュメントコメントと属性(`#[...]`)も関数の範囲に含める |
| `func-grep -T timeout` | **関数の外**のヒットも返す(下記) |
| `func-grep -l open -t python` | 一致した関数の位置と名前だけ一覧 |
| `func-grep -C 2 open` | 関数全体ではなく、ヒット行の前後 2 行とシグネチャだけ表示 |
| `func-grep --max-lines 20 open` | 各関数を 20 行で打ち切り |
| `func-grep --rank -m 5 open` | 関連度順(名前一致 > ヒット数)で上位 5 件 |
| `func-grep -g 'src/**' -g '!*_test.go' open` | glob で対象を絞る / `!` で除外 |
| `func-grep --json open` | JSON Lines で出力(ツール・LLM 連携向け) |

- `-e` を使うと、grep と同様に先頭の位置引数はパスとして扱われます。
- 大文字小文字はスマートケース(パターンが全部小文字なら区別しない)。`-i` / `-s` で固定できます。
- 入れ子の関数では、ヒットは一番内側の関数に帰属します。外側の関数は、内側に含まれない自前のヒットがあるときだけ表示されます。
- 終了コード: 一致あり 0、一致なし 1、エラー 2。
- ファイル数が多いときは自動で並列に検索します(`-j N` で並列数を指定、`-j 1` で無効)。

### 関数の外のヒット(`-T`, `--top`)

既定では名前付きの関数の中のヒットだけを返します。`-T` を付けると、すべてのヒットを返します。

- **無名のコールバック**の中のヒットは、そのコールバックを 1 つの結果として返します。名前は呼び出しから付けるので、
  テストが読みやすくなります: `describe('api').it('fetches user')`、`t.Run("ok")`、`it "works"`(Ruby)。
  対象は名前付き関数の外にあるコールバックだけです。関数の中の `ids.map(x => ...)` は、これまでどおりその関数に属します。
- それ以外のヒットは、それを含む**文やメンバー**として返します。import、定数、クラス属性、struct の定義、設定の dict などです。
- クラスや複合文の見出し行(`class Model(Base):`)のヒットは、本体全体ではなく見出しだけを返します。

これらの結果の種類は `callback` か `toplevel` です。`-d` と組み合わせると、定数や型の直前のコメントも一緒に返します。
`-n` と組み合わせると、コールバックを名前で検索できます(`func-grep -T -n "it('fetches"`)。

実在の 4 リポジトリ(flask、gin、axios、ripgrep)で試すと、`rg` が見つける行のうち返したブロックに含まれた割合は、
既定で 48%、`-d` で 53%、`-T` で 100% でした。

### JSON 出力

```json
{"path": "src/config.py", "language": "python", "name": "load_config", "qualname": "load_config",
 "kind": "function", "node_type": "function_definition", "start_line": 1, "end_line": 3,
 "hit_lines": [3], "name_hit": false, "score": 1.333, "code": "def load_config(path):\n..."}
```

行番号は 1 始まりです。

## 文字コード

ソースファイルは UTF-8(BOM の有無は問わない)として読みます。UTF-8 として不正なファイルは
**cp932(Shift_JIS)** として読むので、Windows で書かれた日本語のコードも検索でき、正しく表示されます。
どちらでもない場合は、読めない部分を `�` に置き換えて UTF-8 として扱います。改行は LF でも CRLF でも構いません。

出力は常に UTF-8 です。

## 対応 OS

- **macOS**: Apple Silicon で全テストが通ることを確認済み
- **Linux**: CI(Ubuntu)で全テストが通ることを確認済み。配布しているバイナリは静的リンク(musl)なので、
  ディストリビューションを問わず動きます。ソースからビルドする場合は C コンパイラ(Debian/Ubuntu なら `build-essential`)が必要です
- **Windows**: CI で全テストが通ることを確認済み。パスは他の OS と同じく `/` 区切りで表示します

## 性能

Apple Silicon の Mac での計測です:

| | 時間 |
|---|---|
| 普通のリポジトリ(130〜540 ファイル: flask、gin、axios、ripgrep) | 13〜42 ms |
| 同上、`-d -T` 付き | +0〜7 ms |
| 巨大なツリー(約 2.7 万ファイル: Python 標準ライブラリ + site-packages)、本文検索 | 0.8 秒 |
| 巨大なツリー、最初の 1 件だけ(`-m 1`) | 0.4 秒 |
| 巨大なツリー、関数名検索(`-n Session.request`) | 1.5 秒 |
| 巨大なツリー、よくある名前の関数名検索(`-n '^test_'`) | 6.4 秒 |

関数名検索は、関数名を知るためにファイルを構文解析するので、本文検索より遅くなります。
一致する名前がありえないファイルは、本文を見た時点で解析せずに飛ばします。
`-n -E '^_[a-z]+_$'` のように決まった文字列を含まないパターンでは、全ファイルを解析します(ここでは約 16 秒)。

正規表現エンジンは [`regex`](https://docs.rs/regex) クレートなので、後方参照や先読み(`(?=...)`)は使えません。
使った場合は終了コード 2 のエラーになります。

## 開発

```sh
cargo test
```

- `src/extract.rs`: 全言語の関数の取り出しの単体テスト
- `tests/cli.rs`: 小さなリポジトリでバイナリを実行して動作を確認するテスト
- `tests/golden.rs`: `tests/corpus/` のファイルに約 40 通りのコマンドを実行し、出力を `tests/golden/` とバイト単位で比較するテスト。
  出力を意図して変えたときは `FUNC_GREP_BLESS=1 cargo test --test golden` で作り直し、差分を確認してください

言語を追加するには `src/lang.rs` の `LANGUAGES` に `LangSpec` を足し、名前の取り方が特殊なら
`function_name` / `container_name` に分岐を加えます。
