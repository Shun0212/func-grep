# func-grep

[English](README.md) | 日本語

コードベースを検索して、**ヒットした行ではなく、その行を含む関数をまるごと**返す grep です。
関数の範囲は [tree-sitter](https://tree-sitter.github.io/) で構文解析して求めます。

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
`~/.local/bin` に入れます。Rust も Python も不要です。バイナリは macOS(Apple Silicon、Intel)、Linux(x86_64、arm64)、
Windows(リリースページから zip をダウンロード)向けがあります。それ以外の環境やダウンロードに失敗した場合は、
`cargo` でソースからビルドするか、`uv` で Python 版を入れます。もう一度実行すると最新版に更新されます。

設定は環境変数で行います: `FUNC_GREP_VARIANT=binary|rust|python` で方法を選択、`FUNC_GREP_VERSION=v0.1.0` で
バージョンを固定、`FUNC_GREP_INSTALL_DIR` で入れる場所を変更。

リポジトリが非公開のあいだは、この `curl` の URL にはアクセスできません。自分の GitHub の権限で clone してから実行してください。
[GitHub CLI](https://cli.github.com/) にログインしていれば、この方法でもビルド済みのバイナリをダウンロードします:

```sh
git clone https://github.com/Shun0212/func-grep && sh func-grep/install.sh
```

このリポジトリは git のオブジェクト ID に SHA-256 を使っているので、`cargo install --git` や
`uv tool install git+...` では取得できません。スクリプトは SHA-256 に対応した普通の `git clone` を使います。

### 手元のソースから

```sh
uv tool install .          # どこからでも func-grep が使える
# または開発用に
uv sync && uv run func-grep ...
```

Python 3.10 以上が必要です。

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
- ファイル数が多いときは自動で複数プロセスで検索します(`-j N` で指定、`-j 1` で無効)。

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

出力は常に UTF-8 です。Windows の cp932 のコンソールのように表示できない文字がある環境では、
Python 版はエラーで止まらずにその文字を `?` にして出力します。

## 対応 OS

- **macOS**: Apple Silicon で全テストが通ることを確認済み
- **Linux**: CI(Ubuntu)で全テストが通ることを確認済み。配布しているバイナリは静的リンク(musl)なので、
  ディストリビューションを問わず動きます。ソースからビルドする場合は C コンパイラ(Debian/Ubuntu なら `build-essential`)が必要です
- **Windows**: CI で Rust 版のバイナリをビルドし、簡単な動作確認をしています(全テストはまだ流していません)。
  パスは他の OS と同じく `/` 区切りで表示します

## Rust 版

`rust/` に同じ CLI の Rust 実装があります。フラグ・出力形式・終了コードは Python 版と同じで、
`tests/test_rust_parity.py` が両者の出力がバイト単位で一致することを確認しています。

```sh
cargo install --path rust     # ~/.cargo/bin/func-grep に入る
# または
cd rust && cargo build --release && ./target/release/func-grep "クエリ"
```

Python 標準ライブラリ + site-packages(約 2.7 万ファイル)での目安:

| | Python 版 | Rust 版 |
|---|---|---|
| 本文検索 `-t python lru_cache` | 1.4 秒 | 0.8 秒 |
| 最初の 1 件 `-m 1` | 0.7 秒 | 0.4 秒 |
| 関数名検索 `-n '^test_'`(全ファイル解析) | 19 秒 | 16 秒 |

関数名検索は全ファイルの構文解析(両者共通の tree-sitter の C 実装)が支配的なので差は小さめです。
正規表現エンジンは Rust の `regex` クレートなので、後方参照や先読み (`(?=...)`) は使えません。

## 開発

```sh
uv sync
uv run pytest          # Python 版のテスト + Rust 版との出力一致テスト(cargo があれば)
cd rust && cargo test  # Rust 版の単体テスト
```

言語を追加するには `src/func_grep/languages.py` の `LANGUAGES` に `LangSpec` を足し、
名前の取り方が特殊なら `function_name` / `container_name` に分岐を加えます。
Rust 版は `rust/src/lang.rs` に同じ形で対応する定義があるので、両方に足してください。
