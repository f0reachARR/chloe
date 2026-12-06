# chloe 実装手順

[調査と計画](research-and-plan.md) の設計を、どの順で作るかを定める。
前提が崩れると設計ごと変わる部分（VM の中で Docker が動くか、透過プロキシで差し替えが成り立つか）を先に確かめ、Rust のコードは全体の土台になる「VM を起動してシェルを取る」部分から書き始める。

## 決めた前提

- **ゲスト OS**：Ubuntu 26.04 LTS。
- **ゲストの init**：systemd。dockerd と containerd の管理が素直になる。起動は数百ミリ秒遅くなるが、スナップショットからの復元ではこの差はほぼ効かない。
- **rootfs の作り方**：Dockerfile でビルドしたコンテナのファイルシステムを ext4 イメージに書き出す。パッケージの追加は Dockerfile の変更で済む。
- **VMM**：Firecracker v1.17.0。
- **ゲストカーネル**：Linux 6.18 系。Firecracker の kernel policy では 6.18 のサポートが 2028-06-01 まで続く。Firecracker の検証用設定（`resources/guest_configs/microvm-kernel-ci-x86_64-6.18.config`）を土台に、Docker に必要な設定を重ねる。
- **開発と検証の環境**：KVM が使える手元の Linux マシン。VM を使う統合テストはこのマシンかセルフホストの CI ランナーで回す。

## 段階の一覧

| # | 段階 | 中身 | 終了条件 |
| --- | --- | --- | --- |
| 0 | リポジトリの土台 | Cargo ワークスペース、ツールチェーンの固定、fmt と clippy | 空のクレート群がビルドできる |
| 1 | ゲストイメージ | カーネル、rootfs、Firecracker の手動起動 | VM 内で `docker run hello-world`、`claude`、`codex` が動く |
| 2 | ネットワークの検証 | netns、tap、nftables、mitmproxy の transparent モード、CA の公開、差し替え | 計画書の PoC 確認項目に結果が出る |
| 3 | guest-agent と runner | vsock 越しの PTY と exec、VM に端末をつなぐ CLI | `chloe-runner shell` で VM のシェルに入れる |
| 4 | egress | rama で mitmproxy を置き換える | 段階 2 と同じ確認が rama で通る |
| 5 | gateway | russh、GitHub の公開鍵、PTY 中継、Device Flow | `ssh alice@localhost` で VM に入れる |
| 6 | controller と secrets | DB、ワークスペース管理、シークレットの保管先 | 二人の利用者が別々のシークレットで使える |
| 7 | 運用機能 | エージェントの作業を待つ停止、スナップショット、ポート転送、監査ログ | 作業中のエージェントが止められず、切断と再接続で状態が戻る |
| 8 | 設定のデータベース化と複数の Organization | 許可リスト、規則、トークンの範囲、シークレットを Organization、team、ワークスペースごとにデータベースで持ち、管理者が変えられる | 二つの Organization がそれぞれの設定で使える |
| 9 | 複数台の物理サーバー | コントロールプレーンとランナーのホストを分け、HTTPS (相互 TLS) で通信する | 二台のホストのランナーを一つのゲートウェイから使える |
| 10 | 接続と管理の使い勝手 | ワークスペースのホスト名、Device Flow を必須にしたログインと共通のユーザー名、管理の TUI | `ssh chloe@host` で入れて、`ssh -t chloe@host chloe` で設定を変えられる |
| 11 | Docker を使わないランナー | ランナーを systemd の unit で動かし、root で動かす部分をネットワークの準備に絞る | 段階 6 のテストが、Docker のない root の使えるホストで通る |
| 12 | deb のパッケージ | ゲートウェイ、`chloe-node`、ランナーの部品を Ubuntu の deb にする | Ubuntu 24.04 と 26.04 に `apt install` で入れ、ランナーが動く |
| 13 | ゲストのツールを mise に | ゲストのイメージから Claude Code と Codex を外し、mise を入れる | VM の中で mise でツールを入れて使える |
| 14 | Kubernetes | runner の Pod 化、PVC、NetworkPolicy | 段階 6 のテストが Kubernetes 上で通る |

段階 1 と 2 は互いに依存しないので並行して進められる。
段階 3 から 5 は、それぞれ前の段階の上に積む。

## 確認の進め方

確認は二層に分ける。

- **Rust のテスト**（`cargo test`）：判断の中身を確かめる。controller の停止の予約、作業中のエージェントを待つ停止とその上限、reconcile、問い合わせ用ソケットの答えは、偽のランナーと偽の guest-agent を相手に数秒で確かめる。偽の guest-agent は、本物と同じく `Started` を先に返し、途中で接続を閉じられたらプロセスを止めたことにする。
- **VM を使う確認**（`images/guest/dev/*-test.sh`）：部品がつながっていることを確かめる。本物のゲートウェイ、ランナー、VM を動かし、機能ごとに代表の項目だけを確かめる。判断の細かな場合分けは Rust のテストに任せる。

VM を使う確認は `images/guest/dev/test-all.sh` でまとめて実行する。
どの確認も VM の名前、状態のディレクトリ、ポートが別なので、並べて実行する（段階 7 を終えた時点で 6 つ、171 項目が 57 秒。今の一覧は [開発](../development.md) にある）。
各項目には直前の項目からの秒数が付き、ゲートウェイを通す確認は節ごとの所要時間を最後に出すので、遅くなった箇所はそこから探す。

VM を使う確認では、次のように待ち時間を短く保つ。

- 決まった秒数の `sleep` ではなく、条件（ログの行、ポート、ランナーの状態）が成り立つのを `wait_until` で待つ。
- 停止までの時間（`idle_timeout_secs`）と問い合わせの間隔を、確認と確認のあいだにランナーが止まらない程度に短くする。「止まらないこと」を確かめるときだけ、その時間に数秒を足して待つ。
- 外の API を呼ぶ本物の `claude` と `codex` は、確かめたいこと（フックが呼ばれること）が起きたら止める。Codex は 401 のあと再試行を続けるので、終わるのを待たない。

## 段階 0：リポジトリの土台

- Cargo ワークスペースを作り、計画書のクレート構成（`chloe-gateway`、`chloe-controller`、`chloe-runner`、`chloe-egress`、`chloe-secrets`、`chloe-policy`、`chloe-audit`、`chloe-guest-agent`）を空のまま置く。
- `rust-toolchain.toml` で stable を指定し、ワークスペースの `rust-version` を rama の MSRV に合わせて 1.96 にする。
- 共通の依存（`tokio`、`tracing`、`serde`、`thiserror`、`anyhow`）はワークスペースの依存として一か所で版を決める。
- `cargo fmt --check` と `cargo clippy -- -D warnings` が通る状態を保つ。CI は段階 1 の後、VM なしで回せる範囲から入れる。

## 段階 1：ゲストイメージ

`images/guest/` にビルドの手順を置く。
成果物は `build/guest/` に出し、リポジトリには含めない。

### カーネル

1. Firecracker v1.17.0 の `microvm-kernel-ci-x86_64-6.18.config` を取得する。
2. Docker に必要な設定を断片（`images/guest/kernel/docker.config`）として書く。cgroup v2 の各コントローラー、namespace、overlayfs、veth、ブリッジ、netfilter（nf_tables と iptables 互換）、seccomp、BPF などが対象になる。
3. カーネルの `scripts/kconfig/merge_config.sh` で二つを重ね、`make olddefconfig` で確定する。
4. ビルドはコンテナの中で行い、`vmlinux` を取り出す。
5. moby の `contrib/check-config.sh` を確定した設定に掛け、Docker に必要な項目が揃っているかを確かめる。

ゲストではモジュールを読み込まずに済むよう、必要なものはすべて組み込み（`=y`）にする。

### rootfs

1. `images/guest/rootfs/Dockerfile` で `ubuntu:26.04` から作る。入れるものは systemd、Docker の公式パッケージ（docker-ce、containerd、buildx、compose）、git、curl、tmux、Claude Code、Codex。
2. 利用者 `user`（`docker` グループ所属）を作り、ホームディレクトリは後でワークスペースイメージを重ねる場所にする。
3. コンテナを `docker export` し、`mkfs.ext4 -d` でイメージファイルに書き出す。ホストでループマウントせずに済み、root 権限も要らない。
4. ワークスペース用と Docker 用の空の ext4 イメージも同じ方法で作る（疎ファイル）。

### 手動起動

1. Firecracker v1.17.0 の静的バイナリを取得する。
2. カーネル、rootfs（読み取り専用）、ワークスペース、Docker の三つのドライブ、vsock、tap を JSON の設定ファイルに書き、`firecracker --no-api --config-file` で起動する。
3. この段階ではシリアルコンソールでログインして確かめる。

終了条件は、VM の中で次のことができることである。

- `docker run hello-world` と `docker build` が動く（この段階ではネットワークを NAT で素通しにしてよい）。
- `claude --version` と `codex --version` が動く。
- 再起動してもワークスペースと Docker のイメージに書いた内容が残る。

### 段階 1 の結果（2026-10-16）

終了条件はすべて満たした。
手順は次のとおりである。

```sh
images/guest/kernel/build.sh      # build/guest/kernel/vmlinux
images/guest/rootfs/build.sh      # build/guest/rootfs.ext4
images/guest/dev/run.sh           # VM を起動してシリアルコンソールにつなぐ
images/guest/dev/smoke-test.sh    # 終了条件の自動確認 (2 回起動する)
```

当初の手順から変えた点と、分かったことを記録する。

- **開発用の起動はコンテナの中で行う**：開発機では sudo にパスワードが要り、AppArmor が非特権のユーザー namespace を禁止しているので、tap を作れない。そこで Docker の特権コンテナの中に tap0 と nftables の NAT を作り、その中で Firecracker を動かす。構成は Kubernetes の特権 Pod で動かすランナーと同じ形になる。
- **containerd のデータもディスクイメージに置く**：Docker 29 は containerd のイメージストアを使い、そのデータを `/var/lib/containerd` に置く。ここが overlayfs のルート上にあると overlay を重ねられずにコンテナが起動しないので、Docker 用のイメージを `/var/lib/docker` と `/var/lib/containerd` の両方に bind する。
- **Ubuntu 26.04 では `pivot_root` が util-linux-extra に移っている**。
- **シリアルコンソールに長い行を流すと文字が落ちることがある**ので、確認用のスクリプトは読み取り専用のドライブとして渡す。
- **カーネル**：moby の check-config.sh の必須項目はすべて満たす。足りないのは任意の項目（AppArmor、SCTP、暗号化オーバーレイネットワーク、btrfs など）だけである。

## 段階 2：ネットワークの検証

段階 1 の VM を使い、計画書の PoC 確認項目を順に確かめる。
手順と結果は `docs/poc/` に記録する。

1. ネットワーク namespace を作り、その中に tap と Firecracker を置く。
2. nftables で、tap から外への 80 番と 443 番をプロキシに転送し、それ以外を遮断する。
3. mitmproxy を transparent モードで動かし、CA 証明書をゲストの信頼ストアに入れる。`http://ca.chloe.internal/ca.pem` での公開もアドオンで書く。
4. ホストに束縛したプレースホルダーの差し替えをアドオンで書き、Claude Code と Codex を API キーとサブスクリプションの両方で動かす。
5. 中継のみの宛先（Docker Hub など）を `ignore_hosts` で設定し、CA を入れていないコンテナからのイメージ取得を確かめる。
6. 許可外のホストへプレースホルダーを送り、遮断されることを確かめる。

結果は [段階 2 の検証結果](poc/stage2-network.md) に記録した。
本物の認証情報がないので、サブスクリプションのログインは未確認のまま残っている。

## 段階 3：guest-agent と runner

### 作ったもの

- **`chloe-agent-proto`**：ホストと guest-agent のあいだのプロトコル。一つの接続で一つのプロセスを扱い、長さつきのフレームに postcard で符号化したメッセージを載せる。
- **`chloe-guest-agent`**：ゲストで systemd が常駐させる。vsock の 7000 番で待ち受け、ホスト（CID 2）からの接続だけを受ける。要求ごとに、端末つき（pty-process）かパイプでプロセスを起動する。root 以外の利用者には `runuser` で切り替え、既定の利用者は `user`、既定の作業ディレクトリは `/workspace` にした。musl で静的にリンクし、rootfs のビルドで組み込む。
- **`chloe-runner`**：`shell` と `exec` を持つ CLI。Firecracker の vsock の Unix ソケットに `CONNECT 7000` を書いて guest-agent につなぐ。端末つきのときは raw モードにし、端末の大きさの変化（SIGWINCH）を送る。

VM の起動そのものは、まだ `images/guest/dev/run.sh` のコンテナが行う。
Firecracker を `chloe-runner` から直接起動する部分は、ランナーの管理を作る段階 6 で書く。
そのため、当初の終了条件の `chloe-runner run` は `run.sh` と `chloe-runner shell` の組み合わせに置き換えた。

```sh
CHLOE_DEV_DETACH=1 images/guest/dev/run.sh
target/debug/chloe-runner shell --vsock build/dev/vsock.sock
```

### 結果（2026-10-16）

- ログインシェル、端末の割り当てと大きさ、標準入力、標準エラー、終了コード、利用者の切り替え、作業ディレクトリ、環境変数を `smoke-test.sh` で確かめた。
- 確認スクリプトはシリアルコンソールではなく `chloe-runner exec` で実行するようにした。段階 1 の確認は 54 秒から 20 秒になった。
- シリアルコンソールの root の自動ログインは外した。

guest-agent の認証は、vsock の接続元が CID 2 であることだけに頼っている。
ゲストのカーネルは vsock のループバック（`CONFIG_VSOCKETS_LOOPBACK`）を持たないので、ゲスト内のプロセスが guest-agent に接続することはできない。
ホスト側の Unix ソケットに接続できる者は誰でもゲストの root になれるので、ソケットはランナーの外に出さない（開発用の `run.sh` だけは、ホストの利用者がつなげるよう 0666 にしている）。

## 段階 4：egress

### TLS の実装の選定

rama 0.4.0 の BoringSSL 版の SNI MITM の例は、この開発機で問題なくビルドできた（cmake と clang があり、初回のビルドは 1 分半ほど）。
BoringSSL の経路には、渡した CA で SNI ごとの証明書をその場で発行する仕組み（`ServerCertIssuerKind::ProvidedCa`）があるので、BoringSSL を使う。
rama にはもう一つ、先に上流へ接続してその証明書をまねる方式（`TlsMitmRelayService`）もある。
ただしこの方式は判定の前に上流へ接続してしまい、「許可していない宛先には接続しない」方針と合わないので使わない。

### 作ったもの

- **`chloe-policy`**：段階 2 のアドオンの方針を、HTTP ライブラリに依存しない判定として書き直した。中継のみの宛先、SNI と Host の一致、許可リスト、宛先に束縛したプレースホルダーの差し替え（置換と Basic 認証）を扱う。遮断するときは、一部だけ差し替えた状態を残さない。`net-test.sh` の各項目に対応する単体テストを持つ。
- **`chloe-egress`**：rama による透過プロキシ。nftables が 80 番を 8080 番に、443 番を 8443 番に転送する。
  - 443 番は `SniRouter` で SNI を読み、中継のみの宛先なら復号せずに SNI のホストへ中継する。それ以外はワークスペースの CA で証明書を発行して復号する。
  - 上流へは SNI（平文なら Host）のホストへ接続し、上流の証明書を検証する。
  - WebSocket は Upgrade のヘッダーを残して上流へ送り、確立後のメッセージをそのまま中継する。HTTP/2 の上では Upgrade を送れないので、Upgrade を含む要求は上流との ALPN を HTTP/1.1 に固定する。
  - CA は初回の起動で生成し、ディレクトリに置く（開発用。段階 6 でデータベースに移す）。
  - ログは段階 2 と同じ JSON Lines の形式で、本文を調べたかどうか（`body_scanned`）を加えた。
- **DNS の絞り込み**：ランナーの dnsmasq は、方針の allow と passthrough にある名前だけを上流に問い合わせ、それ以外には NXDOMAIN を返す。

開発用のランナーからは mitmproxy を取り除いた。
`chloe-egress` はホストでビルドしたバイナリをコンテナに渡している（ホストの glibc 2.39 はコンテナの 2.43 より古いので動く）。
本番のランナーのイメージでは、コンテナの中でビルドするように変える。

### 結果（2026-10-16）

`net-test.sh` の 22 項目（段階 2 の 20 項目と DNS の 2 項目）がすべて通った。
Claude Code と Codex は段階 2 と同じく、API に届いてプレースホルダーから差し替えた偽のキーで認証エラーになった。
Codex は WebSocket の握手（401）のあと HTTPS に切り替えており、どちらの経路でも差し替えが効いた。

### 分かっている制限

- **本文を調べる範囲**：Content-Length が 1 MiB 以下の本文だけを調べる。大きさの分からない本文（chunked）と 1 MiB を超える本文は、調べずに上流へ送る。gzip などで圧縮された本文も、圧縮されたまま調べる（Claude Code は API への本文を gzip で送る）。WebSocket のメッセージも調べない。どの場合も、プレースホルダーが登録していない宛先へ本文の中で送られることは防げない。差し替えはヘッダーでしか起きないので、本物の秘密情報が登録していない宛先へ漏れることはない。
- **DNS のワイルドカード**：dnsmasq の `--server=/example.com/` は example.com そのものにも一致するので、`*.example.com` の許可は DNS では少し広くなる。プロキシの判定は `*.example.com` を厳密に扱う。

## 段階 5：gateway

### 作ったもの

- **`chloe-gateway`**：russh による SSH サーバー。認証は公開鍵だけを受ける。
  - SSH ユーザー名は `login` か `login+workspace` で、`login` を GitHub のログイン名として扱う。
  - 提示された公開鍵を `{github_url}/{login}.keys`（既定は `https://github.com`）と照合し、5 分間キャッシュする。ワークスペースのメンバーでなければ GitHub に問い合わせる前に拒否する。
  - セッションチャネルごとに guest-agent へ接続し、シェル、コマンド（`bash -c`）、端末、標準入出力、終了コード、端末の大きさ、シグナルを中継する。環境変数は OpenSSH の既定と同じく `LANG` と `LC_*` だけを受ける。
  - ワークスペースと VM の vsock の対応、メンバーは、段階 6 でワークスペースの管理ができるまで設定ファイル（TOML）に書く。
- Firecracker の vsock への接続処理は `chloe-agent-proto` に移し、`chloe-runner` と共有した。

### 結果（2026-10-16）

`images/guest/dev/gateway-test.sh` で、OpenSSH のクライアントからゲートウェイと guest-agent を通って VM に届くことを確かめた（11 項目）。
GitHub の代わりに、テスト用の公開鍵を返す HTTP サーバーをローカルに立てている。

### 残したもの

- **Device Flow**：GitHub App ができたら、`keyboard-interactive` で Device Flow を行い、得たトークンを個人ワークスペースの GitHub の認証情報として保存する。
- **Organization と team の所属の確認**：GitHub App のインストールトークンで確かめる。ワークスペースの持ち主を team や Organization にする段階 6 と合わせて入れる。
- **ワークスペースの選択メニュー**：ワークスペースを指定しないときに出す。ワークスペースの管理ができてから入れる。
- **ポート転送**：段階 7 で入れる。

## 段階 6：controller と secrets

### 終了条件

`images/guest/dev/mvp-test.sh` で次を確かめる。

- 二人の利用者（alice と bob）が、それぞれの個人ワークスペースに同時に SSH で入れる。
- それぞれのワークスペースのプロキシが、それぞれの利用者の秘密情報だけを差し替える。bob の VM から alice の本物の秘密情報を得る手段はない（alice のプレースホルダーを bob の VM から送っても、差し替えられずにそのまま届く）。
- 最後の接続が切れてしばらくするとランナーが止まり、次の接続で起動し直し、ワークスペースとホームディレクトリの内容が残っている。
- `ssh alice@... chloe ws list` でワークスペースの一覧が出る。

### 進め方

段階 6 は大きいので、次の順に分けて、それぞれをテストつきでコミットする。

1. **6a `chloe-secrets`**：`SecretStore` と、SQLite に置くシークレット（シークレットごとのデータ鍵を AES-256-GCM で暗号化し、データ鍵をマスター鍵で暗号化する。追加認証データに持ち主と名前を入れる）。1Password Connect のクライアントは、本物のサーバーがなくても試せるよう、テスト用のサーバーに対して確かめる。
2. **6b `chloe-controller`**：ゲートウェイと同じプロセスで使うライブラリにする。データベース（利用者、ワークスペース、メンバー、シークレット、ランナー）、ワークスペースの作成と一覧、ワークスペースごとの方針の生成、ランナーの起動と停止を抽象した `RunnerBackend`。開発用には `chloe-dev-runner` のコンテナをワークスペースごとに起動する実装を作る。テストには偽の実装を使い、KVM なしで回す。
3. **6d ゲスト側**：
   - プレースホルダーと CA を、ランナーごとの設定用ドライブで VM に渡し、guest-agent が実行するすべてのプロセスの環境に入れる。ログインシェルは `runuser --login` をやめ、環境を保つ `runuser -u user -- bash -l` にする。
   - ルートの「使い捨て」と「保持」を、カーネルの引数（`chloe.root=persistent`）で切り替える。
4. **6c ゲートウェイの統合**：ワークスペースを設定ファイルではなくデータベースから引き、接続時にランナーを起動し、最後の接続が切れてから一定時間で止める。`chloe` で始まるコマンドはゲートウェイが受け取り、VM には渡さない（`chloe ws create|list|rm`、`chloe secret set`）。シークレットの値は標準入力から読み、VM を通らない。
5. **6e** `mvp-test.sh` を通す。
6. **6f GitHub App**：インストールトークンの発行、Organization と team の所属の確認、`keyboard-interactive` での Device Flow、ユーザートークンの保存と差し替え。利用者の GitHub App の情報が要るので最後にする。

### 決めたこと

- **プレースホルダーはワークスペースごとに固定する**：計画書では「ランナーの起動ごとに乱数」としていたが、ワークスペースの作成時に一度だけ作ってデータベースに置く。`codex login --with-api-key` は API キー（ここではプレースホルダー）を永続化したホームディレクトリに書くので、起動ごとに変えると古い値が残って認証エラーになる。プレースホルダーは宛先に束縛されているので、漏れても害がない。作り直したいときのために `chloe secret rotate` を用意する。
- **シークレットの持ち主**：シークレットは持ち主（利用者、team、Organization）と名前で識別する。ワークスペースの差し替え規則は、そのワークスペースの持ち主のシークレットから作る。個人のシークレットは個人ワークスペースにだけ入り、共有ワークスペースには入らない。
- **秘密情報のランナーへの渡し方**：開発用の実装では、ランナーのコンテナの環境変数で渡す（`docker inspect` で見える）。ランナー専用の API で渡す方式は強化の段階に回す。

### 結果（2026-10-16、6a〜6e）

`images/guest/dev/mvp-test.sh` の 30 項目がすべて通った。
本物の API キーは使わず、偽の値をシークレットに登録して確かめた。

- **6a `chloe-secrets`**：`SecretDb`（エンベロープ暗号化した SQLite のシークレット）、`MasterKey`、1Password Connect のクライアント、`op://`、`file:`、`env:` の参照の解決。マイグレーションはリポジトリの `migrations/` に一つにまとめ、`chloe-secrets` が持つ。
- **6b `chloe-controller`**：シークレットの種類の一覧（`anthropic_api_key`、`claude_oauth_token`、`openai_api_key`、`github_token`）、ワークスペースの持ち主と名前、データベース、方針とゲストの環境変数の組み立て、接続数を数えてランナーを起動と停止する `Controller`、開発用の `DockerBackend`。差し替えの規則とプレースホルダーの環境変数は、持ち主がシークレットを登録した種類だけに作る（登録していないプレースホルダーを VM に入れると、ツールがサブスクリプションのログインを試さなくなる）。
- **6d ゲスト側**：設定用ドライブ（`/dev/vdd`）で環境変数と CA 証明書を渡し、guest-agent と `/etc/profile.d/chloe.sh` が読む。ログインシェルは環境を保つ `runuser -u user -- bash --login` にした。ルートの保持は `chloe.root=persistent` で切り替え、`root-test.sh` で確かめた。
- **6c ゲートウェイ**：ワークスペースをデータベースから引き、接続時にランナーを起動する。`chloe ws ...` と `chloe secret ...` はゲートウェイが処理する。

途中で分かったこと：

- **ルートを保持すると、停止時にデータが書き出されないことがあった**：ルートの overlay がワークスペースのディスクを使い続けるので、systemd がマウントを外してもディスクが閉じられず、最後の `sync` より後の書き込みが失われていた。停止の直前に `sync` するフック（`/usr/lib/systemd/system-shutdown/chloe-sync`）を入れて直した。
- **一つのプレースホルダーを複数の宛先の規則で差し替える**：GitHub のトークンは `github.com`（Basic 認証）と `api.github.com`（Bearer）で別の規則になるので、同じプレースホルダーを持つ規則のどれかが宛先を許していれば束縛された宛先とみなすよう `chloe-policy` を直した。
- **ランナーのコンテナが root のファイルを残す**：状態のディレクトリにログや CA を root で書くと、ホストの利用者が消せなくなる。`chloe-egress` をディレクトリの持ち主の権限で動かすようにした。

### 6f の結果（2026-10-16）

- **`chloe-github`**：アプリの JWT、インストールトークン（期限の 5 分前まで使い回す）、Organization と team の所属の確認（5 分間覚えておく）、Device Flow、ユーザートークンの更新。
- **ゲートウェイ**：`github_app` を設定すると、アプリの Organization のメンバーがログインでき、Organization と team のワークスペースには GitHub 上の所属で入れる。公開鍵を登録していない利用者は keyboard-interactive で Device Flow を行う。`chloe github login|status|logout` を足した。
- **GitHub のトークンの渡し方**：個人のワークスペースには Device Flow で得たユーザートークンを（失効まで 1 時間を切っていれば更新して）、team と Organization のワークスペースにはインストールトークンを、ランナーの起動時に渡す。
- **ゲストの git**：GitHub に HTTPS でつなぎ、認証ヘルパーがプレースホルダーを返す。
- `images/guest/dev/github-test.sh` で、GitHub のふりをするサーバーに対して 20 項目を確かめた。
- 本物の GitHub（ForteFibre にインストールしたアプリ）でも次を確かめた。
  - インストールトークンの発行と Organization の所属の確認（メンバーは true、メンバーでない利用者は false）。
  - `allowed_users` を空にして、GitHub に登録した公開鍵と Organization の所属だけでログインできる。
  - `chloe github login` の Device Flow（ブラウザで承認）。ゲートウェイのログにトークンは出ない。
  - 個人のワークスペースの VM にはプレースホルダーだけがあり、`api.github.com/user` がプレースホルダー経由で利用者本人として答える。非公開リポジトリへの `git ls-remote` が、401 のあと認証ヘルパーとプロキシの差し替えで通る。`git@github.com:` のリモートも HTTPS に読み替えて通る。
  - Organization のワークスペースにはインストールトークンが渡る（`/installation/repositories` が見え、`/user` は使えない）。

6f で残したもの：

- **ランナーが動いているあいだのトークンの更新**：トークンはランナーの起動時にだけ渡す。ユーザートークンは 8 時間、インストールトークンは 1 時間で失効するので、それより長く動き続けるランナーでは GitHub の操作が認証エラーになる。ランナーのプロキシが新しいトークンを受け取れるようにする（ランナー専用の設定 API と合わせて入れる）。
- **インストールトークンの絞り込み**：Organization の管理者がワークスペースごとにリポジトリと権限を決める仕組み。今はインストールに与えたリポジトリと権限をそのまま使う。
- **keyboard-interactive の自動テスト**：OpenSSH のクライアントで入力を流し込む必要があり、まだ手で確かめていない。
- **team と Organization のシークレット**：管理コマンドは今、接続した利用者の個人のシークレットだけを扱う。
- **`chloe secret rotate`**：プレースホルダーの作り直し。データベースの操作はあり、コマンドがない。
- **ワークスペースの選択メニュー**：今は指定がなければ個人の `default` に入る。
- **`chloe ws rm` のディスク**：ワークスペースを消しても、ランナーの状態のディレクトリ（ディスクのイメージ）は残る。

### パスの規則（2026-10-16）

`chloe-policy` に、宛先、メソッド、パスで要求を許すか拒否するかを決める規則を足した。
ゲートウェイの設定の `[[policy.rules]]` に書き、すべてのワークスペースに効く（書き方は `images/guest/dev/gateway.example.toml`）。

- 上から順に評価し、最初に一致した規則の `allow` か `deny` で決める。どれにも一致しなければ許可リストだけで判定する。
- パスのグロブは、`*` が一つの階層の中、`**` が 0 個以上の階層に一致する。
- 照合の前に、パーセントエンコードを戻し（`%2F` を除く）、`//`、`.`、`..` を解決する。根より上を指すパスは `bad-path` で拒否する。大文字と小文字は区別しない。
- 拒否した要求は 403 を返し、ログに規則の名前を残す。
- 中継のみの宛先は復号しないので、規則は効かない。

`net-test.sh` で、許可、拒否、メソッドでの拒否、`..` による回り込み、規則に当たらない要求を確かめた。

残したもの：ワークスペースごとの規則（Organization の管理者が決める）、git の push の本文を読んだブランチ単位の拒否、GraphQL の中身の判定。

### この段階に入れないもの

スナップショットと実行中のプロセスへの再接続、ポート転送（段階 7）、Kubernetes の実装（段階 8）、ランナー専用の設定 API、CA の秘密鍵のデータベースへの移動、宣言からのワークスペース専用イメージ。

## 段階 6g：動いているランナーへの更新

ランナーの起動時にだけシークレットを渡していると、ユーザートークン（8 時間）やインストールトークン（1 時間）より長く動くランナーで GitHub の操作が失敗する。
`chloe secret set` の結果も、ランナーを止めるまで効かない。

- `chloe-egress` に、ランナーの状態のディレクトリに置く制御用の Unix ソケットを持たせ、方針と本物の値を動いたまま入れ替えられるようにする。
- controller は、動いているランナーの方針と値を作り直して送る操作を持つ。ゲートウェイは、一定の間隔で GitHub のトークンを更新して送り、`chloe secret set` と `rm` のあとにも送る。
- 段階 8 で設定をデータベースで変えられるようにしたとき、同じ口で方針を入れ替える。

結果（2026-10-16）：`chloe-egress` の `--control` ソケット、`RunnerBackend::update`、`Controller::refresh`、ゲートウェイの定期的な更新（`refresh_interval_secs`、既定 10 分）と `chloe secret set|rm`、`chloe github login` のあとの更新を入れた。`mvp-test.sh`（35 項目）で、動いているランナーのシークレットを変えると、そのランナーのプロキシだけが新しい方針に入れ替わることを確かめた。
VM の環境変数（プレースホルダー）は起動時に決まるので、起動時になかった種類のシークレットを使うには、ワークスペースを一度止める必要がある。

## 段階 6h：本物の値の問い合わせ

6g までは、本物の値をランナーのプロキシのメモリに持たせ続けていた（起動時は環境変数、更新は送り込み）。
これを、プロキシは差し替えの規則とプレースホルダーだけを持ち、差し替えのたびにコントロールプレーンへ本物の値を問い合わせて、使い終わったらすぐ捨てる形に変える。

- **本物の値を持ち続けるのはコントロールプレーンだけになる**：ランナーのプロセスのメモリ、コンテナの環境変数（`docker inspect`）、更新用のソケットから本物の値がなくなる。
- **取り消しと更新がすぐ効く**：コントロールプレーンで値を消したり更新したりすると、次の要求から効く。GitHub のトークンの更新も、問い合わせのときにコントロールプレーンが行う。
- **監査**：いつ、どのワークスペースが、どのシークレットを使ったかをコントロールプレーンが記録する。
- **引き換え**：コントロールプレーンが止まると、本物の値が要る要求は失敗する（503）。問い合わせの分だけ要求が遅くなる。キャッシュは持たない。

作り方：

- controller が、ランナーごとに専用の問い合わせ用ソケット（ランナーの状態のディレクトリの `broker.sock`、権限 600）で待ち受ける。ソケットがランナーごとなので、どのランナーからの問い合わせかはソケットで決まり、そのワークスペースに許したシークレットだけを返す。
- 値の出どころは controller の `SecretSource` にまとめる。データベースのシークレットはそのまま、GitHub のトークンはゲートウェイが（期限が近ければ更新して）答える。
- `chloe-policy` の判定を二段に分け、判定ではどのヘッダーをどの規則で差し替えるかだけを決め、値を受け取ってから書き換える。
- 6g の制御用ソケットは、方針（許可リストや規則）の入れ替えにだけ使う。
- 問い合わせのやり取りは、段階 9 で HTTPS（相互 TLS）に置き換えやすいよう、一行の JSON の要求と応答にする。

結果（2026-10-17）：

- `chloe-policy`：`evaluate` が差し替えの予定（`Substitution`）を返し、`apply` で本物の値を当てる。値が一つでも得られなければ何も書き換えない。
- `chloe-egress`：`--broker` のソケットに差し替えのたびに尋ね、書き換えたら値を捨てる（受け取った行も上書きして消す）。値を得られなければ 503。`--broker` がなければ開発用に環境変数から読む。制御用ソケットは方針だけを受け、本物の値を含む更新は拒否する。
- `chloe-controller`：ランナーの起動の前に `broker.sock` で待ち受け、止めたら片づける。答えるのはそのワークスペースで使える種類だけで、答えるたびに種類を記録する。`DynamicSecrets` で GitHub のトークンを足す。
- ゲートウェイ：GitHub のトークンを問い合わせのときに答える（ユーザートークンは期限が 5 分を切っていれば更新し、同時の更新は錠で一つずつにする）。6g の定期的な送り込みは外した。
- `mvp-test.sh`（38 項目）で、ランナーのコンテナの環境変数に本物の値がないこと、問い合わせが記録されること、値を変えると次の要求から効くこと、ゲートウェイを止めると本物の値が要る要求だけが 503 になることを確かめた。`github-test.sh`（22 項目）で、Organization のワークスペースの GitHub のトークンも問い合わせで答えることを確かめた。

残したもの：問い合わせの監査を、SSH の接続の監査とまとめて残す仕組み（段階 7 の監査ログ）。ゲートウェイの再起動のあいだ、動いているランナーの問い合わせ用ソケットは待ち受けが止まるので、再起動後に動いているランナーへ待ち受けを張り直す必要がある（今は再起動で controller がランナーを見失う。段階 7 で扱う）。

## 段階 7：運用機能

### エージェントの作業を待つ停止

最後の接続が切れても、VM の中で Claude Code や Codex が作業を続けているあいだは、ランナーを止めない。

- Claude Code と Codex のフック（`UserPromptSubmit`、`PostToolUse`、`Stop`、`SessionEnd` など）で、作業の始まり、途中、終わりをゲストの `/run/chloe/activity/` に記録する。フックはゲストのイメージの管理用の設定（Claude Code の managed settings、Codex の `hooks.json`）に入れ、利用者の設定に依らずに効かせる。
- guest-agent に、作業中の印があるかを答える要求を足す。印は一定時間（たとえば 30 分）更新がなければ古いものとみなし、エージェントが落ちて印が残っても止められるようにする。
- controller は、停止の前に guest-agent に問い合わせ、作業中なら停止を延ばして、一定の間隔で問い合わせ直す。延ばせる長さには上限を設ける。

### ゲートウェイの再起動からの復旧

ゲートウェイ（と同じプロセスの controller）が落ちたり更新で再起動したりしても、動いているランナーと VM の中の作業を失わないようにする。

- controller は、起動したランナーをデータベースの `runners` の表に記録する。
- ゲートウェイは起動時と一定の間隔で reconcile する。記録と実際に動いているランナー（`RunnerBackend::list`）を突き合わせ、記録のあるランナーは引き取って問い合わせ用ソケットで待ち受け直し、接続がなければ停止の予定を入れる。記録のないランナーは止め、動いていないランナーの記録は消す。

### 結果（2026-10-17）

`images/guest/dev/lifecycle-test.sh` の 17 項目がすべて通った。

- **フック**：Claude Code では始まりと終わりの両方のフックが呼ばれる。Codex はターンが失敗したとき（テストでは 401）に終わりのフックを呼ばないので、印が残る。
- **残った印**：`chloe-activity` が印にエージェント本体（祖先のプロセスのうち名前が `claude` や `codex` のもの）のプロセス ID を書き、guest-agent はそのプロセスが終わっていれば印を消す。プロセス ID がない印は、30 分の期限だけで判断する。
- **作業待ち**：接続を切っても、作業中の印があるあいだはランナーが止まらず、印のプロセスが終わると止まる。
- **再起動**：ゲートウェイを止めてもランナーは動き続け、起動し直したゲートウェイが引き取る。引き取ったあとも本物の値の問い合わせに答え、接続がなければ止める。持ち主のないランナー（記録にないコンテナ）は reconcile で止める。

設定は `idle_timeout_secs`、`activity_poll_secs`、`max_busy_wait_secs`、`reconcile_interval_secs`。

### ポート転送

`ssh -L 8080:127.0.0.1:3000 alice@chloe` で、VM の中で動かしている開発用のサーバーに手元からつなげるようにする。

- ゲートウェイは `direct-tcpip` のチャネルを受け、guest-agent に VM の中から宛先へ TCP で接続させる。guest-agent はつながったら `Connected` を返し、以後はメッセージではなく生のバイト列を中継する。つながらなければ、ゲートウェイはチャネルを断る。
- 宛先は制限しない。guest-agent の接続は VM の中から出るので、VM の中のシェルからつなげる宛先にしか届かない（外への通信はランナーのプロキシの方針に従う）。
- ポート転送をした SSH の接続があるあいだは、転送中の TCP の接続がなくてもランナーを止めない。`ssh -N -L` で開いたまま、ときどきブラウザで開く使い方では、接続のあいだにランナーが止まると VM の中のサーバーも止まってしまう。
- リモートの転送（`ssh -R`）と、Unix ソケットの転送は扱わない。

### 監査ログ

ゲートウェイの設定の `audit_log` に、監査イベントを JSON Lines で追記する（権限 600）。
`tracing` のイベントのうち、target を `audit` にしたものだけを書く。

- **ログイン**：成功（`authenticated`、`method` は `publickey` か `device_flow`）と拒否（`rejected`）。
- **セッション**：開始（`session started`、`kind` は `shell` か `exec`、端末の有無）と終了（`session ended`、終了コード）。利用者のコマンドの引数はトークンを含むことがあるので残さない。
- **ポート転送**：宛先と、つながらなかったときの理由。
- **管理コマンド**：`chloe ...` の引数。シークレットの値は標準入力で受けるので引数に入らない。
- **ランナー**：起動、停止、引き取り、持ち主のないランナーの停止、controller の知らないうちに止まったランナー。
- **シークレット**：問い合わせに答えた（`secret served`）か答えなかったかと、ワークスペースとシークレットの種類。値は書かない。GitHub のユーザートークンの更新。

遮断した通信と差し替えた通信は、各ランナーの `requests.jsonl`（`chloe-egress` の HTTP ログ）に残る。
監査の記録は、この二つを合わせたものになる。

### 結果（2026-10-17、ポート転送と監査ログ）

`lifecycle-test.sh` に、ポート転送と監査ログの項目を足した。

- **ポート転送**：VM の中の HTTP サーバーに転送でつながり、閉じたポートへの転送は断られる。転送している SSH の接続があるあいだはランナーが止まらず、切ると止まる。
- **監査ログ**：ログイン、セッションの開始と終了、管理コマンド、ランナーの起動、引き取り、持ち主のないランナーの停止、シークレットの問い合わせ、ポート転送とその失敗が残る。本物の値と、利用者のコマンドの引数は残らない。

### スナップショット

止めるときにスナップショットに取り、次の接続で戻すことを PoC で確かめた（[結果](poc/stage7-snapshot.md)）。
戻すのは 0.8 秒、コールドブートは 2.9 秒で、差は小さい。
一方で、ワークスペースごとにメモリの大きさのファイルが要り、戻したあとのゲストの時刻を直す仕組みも要る。
当面はコールドブートを続け、VM の中で動かしたままのプロセスを止めずに残したいという要望が出てから採る。

## 段階 8：設定のデータベース化と複数の Organization

複数の Organization で使うことを見込み、ゲートウェイの設定ファイルに書いている設定を、データベースから変えられるようにする。

- **設定の層**：全体（ゲートウェイの設定）、Organization、team、ワークスペースの順に重ね、下の層が上の層に足したり上書きしたりする。対象は許可リスト、中継のみの宛先、パスの規則、ルートの扱いの既定、インストールトークンのリポジトリと権限。
- **管理者**：Organization の設定は、GitHub でその Organization の管理者（`admin` の役割）である利用者が変えられる。team の設定は、team の maintainer が変えられるようにするかを決める。
- **管理コマンド**：`chloe org ...`、`chloe policy ...` のように、SSH の管理コマンドで設定を読み書きする。変えた設定は、段階 6g の口で動いているランナーにも送る。
- **複数の Organization**：一つの GitHub App を複数の Organization にインストールして使う。今の `organization` の一つだけを前提にしている部分（所属の確認、インストールトークン）を、インストールごとに扱うように広げる。
- **シークレット**：Organization と team のシークレットを、その管理者が登録できるようにする。

### 決めたこと（2026-10-17）

- **使える Organization**：GitHub App をインストールしたすべての Organization。そのどれかのメンバーであればログインできる。だれでもアプリをインストールできると、だれでも chloe を使えてしまうので、GitHub App は非公開（持ち主のアカウントだけがインストールできる）にしておく。
- **設定を変えられる人**：Organization と、その team の設定は、GitHub でその Organization の管理者（`admin` の役割）である利用者だけが変えられる。
- **シークレットを登録できる人**：Organization のシークレットは Organization の管理者が、team のシークレットは Organization の管理者と team の maintainer が登録、変更、削除できる。メンバーはワークスペースの中で使えるが、値は読めない（プレースホルダーだけが見える）。
- **インストールトークンの範囲**：既定では、アプリのインストールのすべてのリポジトリと権限のトークンを渡す。Organization の管理者は、Organization や team ごとに、リポジトリの一覧と権限（たとえば `contents: read`）に絞れる。
- **個人のワークスペース**：全体の設定だけを使う。所属する Organization の設定は重ねない（どの Organization の設定を使うかが決まらないため）。

### 進め方

1. **8a 複数の Organization**：`chloe-github` を、インストールごとにインストールトークンを持ち、Organization を指定して所属を確かめる形にする。ゲートウェイのログインとワークスペースの所属の確認を、インストールしたすべての Organization に広げる。
2. **8b 役割**：Organization の管理者と team の maintainer を GitHub に問い合わせる（`/orgs/{org}/memberships/{user}` の `role`、`/orgs/{org}/teams/{team}/memberships/{user}` の `role`）。
3. **8c 設定の層**：データベースに Organization と team の設定（許可リスト、中継のみの宛先、パスの規則、ルートの扱いの既定）を置き、全体、Organization、team の順に重ねて方針を作る。`chloe policy show|set|rm <持ち主>` で読み書きし、変えたら動いているランナーに送る。
4. **8d Organization と team のシークレット**：`chloe secret set|rm|list --owner <持ち主>` を、8b の役割で許す。
5. **8e インストールトークンの範囲**：設定の層に、リポジトリと権限を足し、インストールトークンを発行するときに指定する。範囲ごとにトークンをキャッシュする。

各段階の確認は、GitHub のふりをするサーバーに Organization を二つ置いて、`github-test.sh` に足す。

### 結果（2026-10-17）

`github-test.sh` の 56 項目を含め、VM を使う確認の 210 項目がすべて通った。
本物の GitHub でも、インストールの一覧、インストールトークンの発行、Organization での役割（`admin`）を確かめた。

- **8a 複数の Organization**：`/app/installations` から Organization ごとのインストールを調べ（5 分覚えておく）、Organization を指定してインストールトークンを発行し、所属を確かめる。App の設定の `organization` と `organizations` は任意で、書けば使う Organization を限る。アプリを Any account で公開するときは、ここで限る（[GitHub App の準備](../github-app.md)）。
- **8b 役割**：所属は `/orgs/{org}/memberships/{user}` と team の memberships で確かめ、招待を承諾していない利用者はメンバーとみなさない。Organization の `admin` と team の `maintainer` を返す。
- **8c 設定の層**：データベースの `policies` に Organization と team の設定を置き、全体、Organization、team の順に重ねる。許可リストは足し合わせ、パスの規則は上の層を先に並べる（最初に一致した規則で決まるので、下の層は上の層の規則を覆せない）。中継のみの宛先は、Organization と team の設定には書けない。復号しないので規則が効かず、書けると上の層の規則を素通りする宛先を作れてしまうためである。ルートの扱いの既定とインストールトークンの範囲は、もっとも下の層の値を使う。`chloe policy show|set|rm OWNER`（TOML）で読み書きし、変えたらその持ち主（Organization なら team も）の動いているランナーに送る。設定を変えられるのは、Organization の管理者とゲートウェイの設定の `admins`（サーバーの運用者）である。
- **8d シークレット**：`chloe secret list|set|rm --owner OWNER`。team のワークスペースは、team になければ Organization のシークレットを使う（同じ種類なら team のものが優先する）。
- **8e インストールトークンの範囲**：設定の `[github]` の `repositories` と `permissions` で発行し、範囲ごとにキャッシュする。

あわせて、動いているワークスペースへの更新を次のように直した。

- **プレースホルダーの入れ直し**：シークレットの種類が変わったら、controller が guest-agent に環境変数を送り（`SetEnv`）、`/run/chloe/env` を書き換える。ランナーを起動し直さなくても、このあとに開くシェルに新しいプレースホルダーが入る。すでに開いているシェルの環境は変わらない。
- **VM の DNS の許可リスト**：dnsmasq が上流に問い合わせる名前の一覧はコンテナの起動時に決まっていたので、動いたまま許可リストに足した宛先の名前を VM が引けなかった。一覧を `--servers-file` に書き、方針を入れ替えるときに書き直して読み直させる。

残したもの：設定の変更の履歴（今は最後に変えた人と時刻だけ）、team の maintainer による team の設定の変更、設定の層へのワークスペースの層の追加。

更新するときの注意：`dns-update.sh` を入れる前のランナーのイメージで動いているランナーは、ゲートウェイを入れ替えて引き取ったあとに方針を入れ替えると、プロキシの方針は入れ替わるが DNS の許可リストを作り直せずに失敗する（`docker exec` が見つからないスクリプトで失敗する）。そのランナーは一度止めて、新しいイメージで起動し直す。

## 段階 9：複数台の物理サーバー

今はゲートウェイ、controller、ランナーが一台のホストにあり、Unix ソケットと Docker の CLI でつながっている。
物理サーバーが複数台になったときのために、次のように分ける。

- **コントロールプレーン**：ゲートウェイ、controller、シークレット、データベース。一か所（冗長化するなら数台）に置く。データベースは PostgreSQL に移す。
- **ランナーのホスト（`chloe-node`）**：各物理サーバーに置く常駐プロセス。ランナーの起動と停止、方針の入れ替え、guest-agent への接続の中継を、コントロールプレーンからの HTTPS の API で受ける。
- **通信**：コントロールプレーンと `chloe-node`、ランナーのプロキシとシークレットの問い合わせのあいだは、HTTPS（相互 TLS）にする。ランナーごとに短命のクライアント証明書かトークンを発行し、問い合わせたランナーを特定する。
- **端末の中継**：ゲートウェイから VM の guest-agent への接続は、`chloe-node` が vsock を HTTPS の上（Upgrade した接続）に中継する。
- **置き場所**：ワークスペースのディスクはホストのローカルにあるので、ワークスペースは作ったホストに結びつける。ホストの空きで新しいワークスペースの置き場所を決める。ホストをまたいで移すのは、ディスクを複製する別の作業として扱う。
- `RunnerBackend` に、`chloe-node` へ HTTPS で頼む実装を足す。Docker の実装は一台用の開発環境として残す。

あわせて、`chloe` の管理コマンドで行う読み書き（ワークスペース、シークレット、設定）を、HTTP(S) の API からも行えるようにする。

### 決めたこと（2026-10-17）

- **データベース**：SQLite のままにする。データベースを使うのはコントロールプレーンだけで、ホストを分けるのに PostgreSQL は要らない。コントロールプレーンを冗長化するときに移す。
- **証明書**：コントロールプレーンが CA を持ち、`chloe-node` の証明書を発行する。`chloe-gateway node add <名前> --url <URL>` で一度だけ使える参加用のトークンを作り、`chloe-node join` がそのトークンで鍵の署名を頼む。トークンには CA の証明書の指紋を含め、`chloe-node` は最初の接続でコントロールプレーンを確かめる。
- **本物の値の問い合わせ**：ランナーのプロキシは今と同じくホストのローカルの Unix ソケットに尋ね、`chloe-node` がそれを相互 TLS でコントロールプレーンへ中継する。コントロールプレーンは、問い合わせてきた `chloe-node`（クライアント証明書）に置いたランナーの問い合わせにだけ答える。`chloe-node` が乗っ取られても、そのホストのランナーのシークレットまでに留まる。ランナーごとの資格情報は作らない。
- **管理 API の認証**：`chloe token create [--expires 30d]` で SSH から発行するトークンを `Authorization: Bearer` で渡す。データベースにはハッシュだけを置き、失効と期限を持つ。トークンの権限は、発行した利用者の権限と同じにする。

### 進め方

1. **9a ランナーとの接続の抽象化**：controller とゲートウェイが vsock のパスと問い合わせ用ソケットのパスを直接使っている部分を、`RunnerBackend` の「guest-agent につなぐ」操作と、controller の「問い合わせに答える」操作にまとめる。Docker の実装の動きは変えない。
2. **9b 証明書**：CA、`chloe-node` とコントロールプレーンの証明書の発行、参加用のトークン、ホストの一覧（データベースの `nodes`）。
3. **9c `chloe-node`**：ホストで Docker の実装を動かし、相互 TLS の API で受ける（ランナーの起動、停止、一覧、方針の入れ替え、guest-agent への接続の Upgrade での中継）。ランナーごとの問い合わせ用ソケットを作り、コントロールプレーンへ中継する。
4. **9d コントロールプレーンの側**：`chloe-node` に頼む `RunnerBackend`、複数のホストへの置き場所の決め方（ワークスペースを最初に起動したホストに結びつけ、新しいワークスペースは動いているランナーが少ないホストに置く）、`chloe-node` からの問い合わせと参加を受ける相互 TLS の API。
5. **9e 管理 API**：管理コマンドの処理を、文字列を返す形から型のある結果を返す形に分け、SSH のコマンドと HTTP の API の両方から使う。API のトークンを発行、一覧、失効するコマンドを足す。
6. **9f 確認**：一台のマシンで `chloe-node` を二つ動かし、ワークスペースが二つのホストに置かれ、それぞれで端末、ポート転送、シークレットの差し替えが動くこと、クライアント証明書のない接続とほかのホストのランナーへの問い合わせが拒否されることを確かめる。管理 API で CRUD と権限を確かめる。

### 結果（2026-10-17）

VM を使う確認は 7 つ、275 項目がすべて通った（並べて 71 秒）。

- **9a**：`RunnerBackend` に `connect_agent`（guest-agent への接続）と `local_broker_socket`（同じホストで問い合わせを待ち受けるときだけ）を持たせ、controller とゲートウェイからパスの扱いをなくした。中継されてきた問い合わせには `Controller::answer_secret` で答える。
- **9b `chloe-mtls`**：CA、証明書の発行（署名要求の名前や用途は使わず、発行する側で決める）、役割を表す CN（`chloe-control-plane`、`chloe-node/<名前>`）、相互 TLS の待ち受け（HTTP/1.1、Upgrade つき）とクライアント、参加の前の CA の指紋での確認。同じ CA が両方の証明書を発行するので、受け取った側が相手の役割を確かめる。
- **9c `chloe-node`**：`join` で証明書を受け取り、`run` で Docker の実装を API で提供する。コントロールプレーンの証明書の相手だけを受け付ける。ランナーごとの問い合わせ用ソケットを起動の前に作り、問い合わせをコントロールプレーンへ中継する。再起動したら、動いているランナーの分を作り直す。
- **9d コントロールプレーン**：設定の `[cluster]` で、ランナーを `chloe-node` のホストに置く。`chloe-gateway node add|list|rm` でホストを登録し、一度だけ使える参加用のトークン（CA の指紋つき）を作る。ワークスペースは最初に起動したホストに結びつけ、新しいワークスペースは置いたワークスペースが少ないホストに置く。内部 API は、そのホストに置いたランナーの問い合わせにだけ答え、断ったら監査ログに残す。つながらないホストのランナーは、記録のとおり動いているものとして扱う（reconcile が片づけない）。
- **9e 管理 API**：管理コマンドの処理を `ops` にまとめ、SSH のコマンドと HTTP(S) の API（設定の `[api]`）の両方から使う。`chloe token create|list|revoke` で、期限と失効のあるトークンを作る。API の呼び出しは `via="api"` とトークンの ID をつけて監査ログに残す。

設定の例は `images/guest/dev/gateway.example.toml`（`[cluster]` と `[api]`）と `deploy/node.toml`。

残したもの：

- ホストをまたいだワークスペースの移動（ディスクの複製）と、ホストが壊れたときの置き直し。
- コントロールプレーンの冗長化と PostgreSQL。
- 証明書の更新と失効の一覧。証明書の有効期間は 1 年で、コントロールプレーンの証明書は起動のたびに発行し直し、`chloe-node` の証明書は `node add` と `join` をし直す。登録を消したホストの証明書は、内部 API でも、ほかのホストの API でも（コントロールプレーンの役割でないので）使えない。一方で、漏れたコントロールプレーンの証明書は、有効なあいだ失効させる手段がない（今は CA を作り直して、すべてのホストを参加し直させる）。
- ホストの空き（CPU、メモリ、ディスク）を見た置き場所の決め方。
- ホストがつながらないあいだにゲートウェイを再起動すると、そのホストのランナーを引き取ったあと、停止の予約で止めようとして失敗し、引き取り直すことを繰り返す（害はないが、警告がそのたびに出る）。
- 登録済みのホストに `node add` をし直しても参加済みのままに見える（証明書を作り直すときは、そのホストで `join` をし直す）。

## 段階 10：接続と管理の使い勝手

段階 9 までで、機能はそろった。
使ってみると、次の三つが不便だった。

- **どのワークスペースにいるか**：VM のホスト名がどれも `chloe` なので、プロンプトを見てもワークスペースが分からない。
- **ログイン**：GitHub に登録した公開鍵だけで入れる。そのため、GitHub のユーザートークンを持たない利用者が出る。個人のワークスペースで GitHub を使うには、別に `chloe github login` が要る。ユーザー名にも GitHub のログイン名を毎回書く必要がある。
- **管理**：シークレットと Organization の設定は、TOML を書いて標準入力から渡す。定義の形を覚えていないと書けない。

### 決めたこと（2026-10-17）

- **ホスト名**：VM のホスト名をワークスペースの名前にする。`/` と `_` は `-` に置き換え、63 文字に収める（`acme/dev/tools` は `acme-dev-tools`）。個人のワークスペースには login を付けない（`default` のまま）。PS1 は変えない。Ubuntu の `~/.bashrc` が PS1 を上書きし、しかもホームディレクトリは残るので、`/etc/profile.d` で決めても効かないからである。ホスト名なら、既定の PS1、tmux、端末のタイトルにそのまま出る。正確な名前は環境変数 `CHLOE_WORKSPACE` で渡す。
- **Device Flow を必須にする**：GitHub App を設定していれば、GitHub に登録した鍵でも、ユーザートークンがない（失効して更新もできない）利用者は Device Flow に進める。公開鍵の段階を部分的な成功にして、keyboard-interactive だけを続けさせる。トークンを取り消しまで確かめるために、接続のたびに GitHub の API を呼ぶことはしない。GitHub App がなければ、今までどおり公開鍵だけで入る。
- **共通のユーザー名**：`git@github.com` と同じく、誰でも同じユーザー名（設定の `ssh_user`、既定は `chloe`）で入れる。GitHub に存在しない名前も同じに扱う（`{github_url}/{name}.keys` が 404 を返すかで決める。通信の失敗は存在しないとはみなさない）。このユーザー名では、Device Flow で承認したアカウントを利用者にし、そのとき使った公開鍵を結び付けて覚える。次からはその鍵で入れる。GitHub には鍵から持ち主を引く API がないので、結び付けはゲートウェイが持つ。一つの鍵は一人にだけ結び付け、ほかの人の Device Flow では結び付け直さない。GitHub のログイン名で入ったときは結び付けない。GitHub から消した鍵が chloe で使えたままになるのを避けるためである。
- **Device Flow のやり直し**：Device Flow は一つの接続で一度だけ行う。失敗したら、やり直すには接続し直す。OpenSSH のクライアントは keyboard-interactive を何度か試し直すので、試し直しのたびにコードを作ると、利用者には新しいコードが次々に出るからである。
- **管理の TUI**：TUI はゲートウェイで動かし、SSH のチャネルに描く（`ssh -t <host> chloe`）。手元に入れる CLI と管理 API のトークンは要らない。操作は管理コマンドと管理 API と同じ `ops` で行う。シークレットと設定は TOML の編集ではなく、欄ごとのフォームで編集する。端末を割り当てない `chloe` は、今までどおりコマンドの一覧を出す。

### 進め方

1. **10a ホスト名**：ランナーがゲストの環境変数で名前とホスト名を渡し、ゲストの `chloe-load-config` がホスト名と `/etc/hosts` を書き換える。
2. **10b ログイン**：公開鍵の結び付け（データベースの `ssh_keys`）、ユーザー名の判定（GitHub のログイン名か、共通のユーザー名か）、トークンの有無による部分的な成功、Device Flow の結果での利用者の決定。`chloe whoami` と `chloe key list|rm` を足す。
3. **10c 管理の TUI**：ratatui のバックエンドを SSH のチャネルに向け（端末の大きさは SSH の pty-req と window-change から得る）、入力のバイト列を terminput でキーにする。フォームの部品（一行の入力、隠す入力、選択、行の一覧）を作り、シークレットと設定を TOML と同じ形に変換する。定義を変えるときは、値を空にした欄に今の値を使う。
4. **10d 確認**：VM を使う確認の `github` に、Device Flow を必須にしたログイン、共通のユーザー名、TUI の操作を足す。TUI は `script` で端末を割り当てた `ssh -tt` を動かし、キーを fifo から送って画面を待つ。

### 結果（2026-10-17）

VM を使う確認は 7 つ、320 項目がすべて通った（並べて 79 秒）。

- **10a**：使い捨てと保持のどちらのルートでも、ホスト名と `/etc/hosts` が変わることを `root` で確かめた。
- **10b**：鍵は合うがトークンがない場合、別のアカウントで承認した場合、組織外の利用者、共通のユーザー名と存在しない名前で入る場合、鍵なしで入る場合、ログアウトしてから入り直す場合を確かめた。クライアントの試し直しを有効にしたままでも、失敗した Device Flow が一つの接続で一度だけであることも確かめた。
- **10b の表示**：askpass には keyboard-interactive の説明が渡らないので、確認ではコードと失敗の理由を監査ログで確かめる。端末では説明が出ることを、`script` で割り当てた端末で一度確かめた。
- **10c**：単体テストで、フォームの移動と入力、値を画面に出さないこと、雛形とシークレットの定義の往復、設定の往復を確かめた。VM を使う確認で、TUI を開き、ワークスペースを作り、Organization のシークレットと設定を見て、閉じ、監査ログに `via="tui"` が残ることを確かめた。

残したもの：

- Device Flow の始まりを絞る仕組み。共通のユーザー名では、本人を確かめる前に Device Flow を始めるので、接続を繰り返されると GitHub App の Device Flow の上限を使い切られるおそれがある。接続元ごとの制限か、同時に待つ Device Flow の数の上限を足す。
- ある名前を GitHub に誰かが登録すると、その名前は GitHub のログイン名として扱われる。それまでその名前で入っていた人は入れなくなる（共通のユーザー名で入れば影響しない）。
- ssh-agent に鍵がいくつもあると、クライアントが最初に出した鍵が結び付く。
- `chloe whoami` と `chloe key list|rm` は、SSH と TUI からしか使えない（管理 API にはない）。
- TUI は、実際の端末での色、罫線、操作中のウィンドウの大きさの変更をまだ確かめていない。大きさの変更は単体テストだけで確かめた。

## 段階 11：Docker を使わないランナー

今のランナーは、ワークスペースごとに特権コンテナ（`chloe-dev-runner`）を起動し、その中で Firecracker とプロキシを動かす。
Docker を使ったのは開発機の事情による（段階 1 の「開発用の起動はコンテナの中で行う」）。
ホストに配置するには、次の三つが不便である。

- **権限**：ゲートウェイと `chloe-node` を動かす利用者は `docker` のグループに入るので、root と同じことができる。
- **配置**：ランナーのコンテナのイメージを、ホストごとにビルドするか写す必要がある。deb のようなパッケージにも入れられない。
- **ビルド**：`chloe-egress` をコンテナ（Ubuntu 26.04）の中で動かすので、ホストの glibc がコンテナより新しいとビルドしたものが動かない。

そこで、ランナーを systemd の unit として動かす `RunnerBackend` の実装（`SystemdBackend`）を足す。
計画書のとおり、物理サーバーではランナーをプロセス群として動かす形になる。
Docker の実装は、開発機での確認（`images/guest/dev/*-test.sh`）のために残す。

### 決めたこと（2026-10-18）

- **権限の分け方**：root で動かすのは、ネットワーク namespace、veth、nftables、tap を作る部分だけにする。egress、dnsmasq、firecracker は `chloe` の利用者で動かす。firecracker は `kvm` のグループで `/dev/kvm` を開き、tap は持ち主を `chloe` にして作っておけば開ける。ディスクの作成と拡大（`truncate`、`mkfs.ext4`、`e2fsck`、`resize2fs`）も `chloe` で行う。root の側が `chloe` の書けるディレクトリのファイルを扱うと、ディスクのイメージをホストのデバイスへのシンボリックリンクにすり替えられ、VM にホストのディスクを渡すおそれがあるからである。
- **ゲートウェイの利用者**：ゲートウェイと `chloe-node` は `chloe` のまま動かす。SSH を外に開くプロセスを root にしないためである。ランナーの unit の操作は、polkit の規則で `chloe` に許す。許すのは `chloe-runner@ws-<番号>.service` の `start`、`stop`、`reload` に限る。
- **unit の形**：パッケージに入れるテンプレートの unit を使う。パスをすべて引数で渡す transient の unit（`systemd-run`）は、polkit で許す範囲を unit の名前で絞りにくいので使わない。
  - `chloe-host-net.service`（root、oneshot、起動のとき）：ホスト側の nftables の表を置く。veth の名前のワイルドカード（`cw*`）で書き、ワークスペースごとには変えない。
  - `chloe-netns@.service`（root、oneshot、`RemainAfterExit`、`StopWhenUnneeded`）：インスタンス名（`ws-3` など）だけを受け取り、ネットワーク namespace、veth、namespace の中の nftables（今の entrypoint.sh の tap0 の規則）、tap0、namespace の中の sysctl（`net.ipv4.ip_unprivileged_port_start=0`。dnsmasq が root でなくても 53 番で待ち受けられる）を作る。止まるときに片づける。
  - `chloe-runner@.service`（`chloe`、追加のグループ `kvm`）：`chloe-netns@` を `Requires=` と `After=` で引き込み、`NetworkNamespacePath=` でその namespace に入る。ディスクの作成と拡大、設定用のドライブ、egress、dnsmasq、firecracker を受け持つ。`Restart=no` にし、止まったランナーの片づけは今と同じく reconcile に任せる。
- **設定の置き場所**：パス（`STATE_ROOT`、`GUEST_DIR`、`EGRESS_BIN`）とアドレスのプールは、root だけが書ける `/etc/chloe/runner.env` に書く。unit は `EnvironmentFile=` で、ゲートウェイと `chloe-node` は起動のときに、同じファイルを読む。パスを書く場所を一つにするためで、一つのホストに置けるランナーの設定は一組になる。ワークスペースごとの値（方針、ゲストの環境変数、ディスクの大きさ、ルートの扱い）は、今と同じく状態のディレクトリの `config/` に書く。
- **外への出口**：veth と NAT で出す。プールの /30 を、起動のときに空いている枠から割り当てる（`chloe-netns-up` が flock をかけて選ぶ）。ワークスペースの番号は使い回さず増え続けるので、番号からは決めない。ホスト側では、veth からホストへの入力と、veth からプライベートアドレス（RFC1918）への転送を落とし、外へ出るときに masquerade する。egress は宛先のアドレスを確かめないので、利用者が個人の規則で内部のアドレスに解決される名前を許すと、VM からホストの内部 API に届きうる。ホスト側の規則でこの経路を塞ぐ。
- **DNS の上流**：namespace の中から `127.0.0.53`（systemd-resolved）には届かない。`/etc/netns/<名前>/resolv.conf` は `ip netns exec` でしか使われないので、`chloe-runner@` で `BindReadOnlyPaths=/run/systemd/resolve/resolv.conf:/etc/resolv.conf` とし、本当の上流を見せる。上流が LAN の中にあるときは、プライベートアドレスを落とす規則の例外にする。
- **方針の入れ替え**：egress には今と同じく `egress.sock` で送る。VM の DNS の許可リストは、`systemctl reload` で作り直す（`ExecReload=` が一覧を書き直し、dnsmasq に SIGHUP を送る）。
- **systemd の操作**：`docker.rs` が `docker` を実行するのと同じく、`systemctl` を子プロセスとして実行する。D-Bus のクレート（zbus など）は使わない。操作は起動と停止のたびに一度ずつで速さは要らず、`systemctl start` はジョブが終わるまで待って結果を終了コードで返すので、ジョブの完了の信号を自分で待つ処理が要らない。polkit の判定は、どちらでも同じく D-Bus の呼び出し元で行われる。手で同じコマンドを打って確かめられる点も、運用で役に立つ。
- **firecracker の入手**：Ubuntu のアーカイブにないので、公式のリリースのバイナリを使う。
- **設定**：`[runner]` に `kind = "docker" | "systemd"` を足す。省いたら `docker` とし、今の設定をそのまま読めるようにする。`kind = "systemd"` のパスは `runner.env` から読む。

外への経路を namespace に持たせない形は、隔離がより強いが後回しにする。
socket の unit に `NetworkNamespacePath=` を付ければ、待ち受けのソケットだけを namespace の中に作り、egress はホストの側で動かせる。
そうすれば ip_forward も NAT も要らないが、DNS を egress が答えることと、egress が内部のアドレスを拒むことが要る。

### 進め方

1. **11a スクリプトの分割**：`images/guest/dev/entrypoint.sh` を、root の部分（`chloe-netns-up`：namespace、tap0、nftables）と、`chloe` の部分（`chloe-runner-start`：ディスク、設定用のドライブ、egress、dnsmasq、firecracker）に分ける。開発用のコンテナも、コンテナの中で前者に当たる準備をしてから後者を実行する形にし、二つの実装で処理が分かれないようにする。既存の VM を使う確認が通ることを確かめる。
2. **11b unit と権限**：三つの unit、polkit の規則、`runner.env` の例、ホスト側の nftables の表を `deploy/` に置く。
3. **11c `SystemdBackend`**：`crates/chloe-controller/src/systemd.rs` に実装し、`[runner]` の `kind`、ゲートウェイの `Backend` の選択肢、`chloe-node` の対応を足す。`chloe-node` は今 `DockerBackend` を直接持ち、問い合わせ用ソケットのパスを具体的な型で引くので、両方の実装を包む型に置き換える。各操作は次のとおり。
   - `start`：`config/` に書いてから `systemctl start chloe-runner@<key>`。
   - `stop`：`systemctl stop`。失敗した unit が一覧に残らないよう、unit に `CollectMode=inactive-or-failed` を付ける（`reset-failed` を polkit で許さずに済む）。
   - `is_running`：`systemctl is-active`。
   - `list`：`systemctl list-units --state=active 'chloe-runner@*'`。
   - `update`：`egress.sock` に送り、`systemctl reload`。
   - `connect_agent` と `local_broker_socket`：変えない。`vsock.sock`、`broker.sock`、`egress.sock` はパスで指す Unix ソケットで、namespace の影響を受けない。
4. **11d 確認**：入れ子の KVM を許した root の使える VM で、ランナーの起動と停止、ゲートウェイの再起動での引き取り、方針の入れ替え（DNS の許可リストを含む）、reconcile、VM からホストと内部のアドレスに届かないことを確かめる。開発機では今までどおり Docker の実装で確かめる。
5. **11e 文書**：インストールと設定の文書に、`kind = "systemd"` での配置と、Docker の実装から移るときの手順を書く。状態のディレクトリの形は変わらないので、ディスクと CA はそのまま引き継げる。ただし、切り替える前にすべてのワークスペースを止める。止めずに切り替えると、動いている Docker のコンテナを、新しい実装が自分のランナーとして見つけられないからである。

### 結果（2026-10-18）

VM を使う確認は 9 つ、398 項目がすべて通った（並べて 80 秒）。

- **11a**：`images/guest/runner/` に、namespace の中の準備（`chloe-runner-net`、root）、プロキシと DNS と Firecracker の起動（`chloe-runner-start`）、DNS の許可リストの作り直し（`chloe-dns-update`）を置いた。開発用のコンテナも同じスクリプトを使い、プロキシ、dnsmasq、Firecracker を状態のディレクトリの持ち主で動かす。dnsmasq は、namespace の中の `net.ipv4.ip_unprivileged_port_start=0` で、root でなくても 53 番で待ち受けられた。Firecracker は、`kvm` のグループと、持ち主を指定して作った tap0 で、root でなくても動いた。
- **11b**：ホスト側のスクリプト（`chloe-host-net`、`chloe-netns-up`、`chloe-netns-down`）、三つの unit、polkit の規則、`runner.env` の例を置いた。Firecracker が終わったあとに残ったプロキシが終了処理を待ち、unit が止まりきるまで数秒かかったので、`KillSignal=SIGKILL` にした（Docker の `docker rm -f` と同じ）。
- **11c**：`local` に Docker と systemd の実装の選択（`RunnerConfig`、`LocalBackend`）と共通の処理（方針とゲストの環境変数の書き込み、プロキシへの方針の送信、guest-agent への接続、状態の削除）をまとめ、`systemd` に `SystemdBackend` を置いた。ゲートウェイと `chloe-node` は `LocalBackend` を使う。ゲートウェイと `chloe-node` の unit は、Docker を必須にしない（`Requires=` を `Wants=` にした）。
- **11d 確認**：開発機には root の権限がないので、systemd を PID 1 にした Docker の特権コンテナ（Ubuntu 24.04、Docker なし）をホストの代わりにし、`deploy/` の unit、polkit の規則、ホストの規則をそのまま使う確認（`images/guest/dev/systemd-test.sh`）を足した。プロセスの利用者、外への通信と DNS、namespace からホストとプライベートアドレスへの遮断、方針の入れ替えでの DNS の許可リストの作り直し、二つのランナーの veth の割り当て、ゲートウェイの再起動での引き取り、polkit が許さない操作、止めたあとの namespace と veth の片づけと枠の再利用を確かめた。
- **実際のホストでの確認**：Docker、tailscale、systemd-resolved が動いている Ubuntu 24.04 のホストに手で置き、同じ項目を確かめた。DNS の上流は `/run/systemd/resolve/resolv.conf` の 1.1.1.1 になった。このホストでは Docker が FORWARD の既定を ACCEPT のままにしていたので、Docker の規則との衝突は起きなかった（Docker が FORWARD を DROP にしているホストは確かめていない）。

残したもの：

- Docker が FORWARD の既定を DROP にしているホストと、ufw を有効にしたホストでの確認。
- ホスト全体の `net.ipv4.ip_forward` を 1 にする。外への経路を namespace に持たせない形（「決めたこと」の最後）にすれば要らなくなる。
- DNS の 53 番は、プライベートアドレスにも通す。外へ出られるのは namespace の中のプロキシと dnsmasq だけで、dnsmasq は許可リストの名前だけを上流に問い合わせるが、上流が変わったときに上流だけに絞り直す仕組みはない。
- `nftables.service` を読み直すと、ホスト側の規則が消える（`chloe-host-net` を起動し直す必要がある）。
- jailer。Firecracker は `chloe` の利用者の権限で動くだけで、chroot、namespace、cgroup の制限はかけていない（seccomp は Firecracker の既定のもの）。
- deb のパッケージ。ランナーの unit とスクリプトの置き場所（今は `/usr/local/lib/chloe/runner`）は、パッケージにするときに `/usr/libexec/chloe` などへ移す。

## 段階 12：deb のパッケージ

今は、ビルドしたものを `install` で手で置く。
ホストを増やすたびに同じ手順を繰り返すことになり、更新でファイルを置き忘れやすい。
段階 11 でランナーのコンテナのイメージが要らなくなったので、ホストに置くものはすべてファイルになり、deb にまとめられる。

### 決めたこと（2026-10-18）

- **パッケージの分け方**：
  - `chloe-common`：`chloe-egress`、ランナーのスクリプト、Firecracker、ランナーの unit 三つ、polkit の規則、`/etc/chloe/runner.env`。利用者 `chloe`（`kvm` のグループ）と、状態のディレクトリ（`/var/lib/chloe`、`/var/lib/chloe/workspaces`）を作る。
  - `chloe-gateway`：`chloe-gateway`、その unit、`/etc/chloe/gateway.toml`。`chloe-common` に依存する。
  - `chloe-node`：`chloe-node`、その unit、`/etc/chloe/node.toml`。`chloe-common` に依存する。
  - `chloe-guest`：ゲストのカーネルとルートファイルシステム（約 2.3GB）。ビルドしたときの Claude Code と Codex を含むので、作るのは指定したときだけにし、公開する場所には置かない。`chloe-common` は `Suggests` で示すだけにする。
- **置き場所**：`/usr/bin`（`chloe-gateway`、`chloe-node`）、`/usr/libexec/chloe`（`chloe-egress`、ランナーのスクリプト、Firecracker）、`/usr/lib/chloe/guest`（ゲストのイメージ）。`deploy/` の unit と設定の例は、手で置くときの `/usr/local` のまま残し、パッケージを作るときにパスを書き換える。手で置く手順を壊さず、元を一つに保つためである。
- **既定の設定**：`deploy/gateway.toml` と `deploy/node.toml` の `[runner]` を `kind = "systemd"` にする。Docker で動かす書き方は、注釈と [設定](../configuration.md) に残す。状態の置き場所は、ゲートウェイのホストでも `chloe-node` のホストでも `/var/lib/chloe/workspaces` にそろえ、`runner.env` を書き換えずに使えるようにする。
- **Firecracker**：Apache-2.0 で再配布できるので、公式のリリースのバイナリを `chloe-common` に入れる。`chloe-runner-start` は、同じディレクトリに `firecracker` があればそれを使い、なければ `PATH` から探す。
- **unit の扱い**：インストールしただけでは、どの unit も有効にせず、起動もしない。設定の例のままでは、ゲートウェイが 22 番で待ち受けて sshd とぶつかり、`allowed_users` も仮の名前だからである。更新のときは、動いているゲートウェイと `chloe-node` だけを起動し直す（動いているワークスペースは止まらない）。ランナーの unit は、更新では止めない。止めるのは `chloe-common` を消すときだけにする。
- **purge**：`/var/lib/chloe` は消さない。マスター鍵を失うと、保存したシークレットを読めなくなるからである。
- **ビルド**：`packaging/deb/build.sh` が Ubuntu 24.04 のコンテナの中でバイナリをビルドし、`dpkg-deb` でパッケージにする。24.04 の glibc（2.39）でビルドすれば 26.04 でも動く。依存（`Depends`）は `dpkg-shlibdeps` で求める。cargo-deb は使わない。Rust のクレートではない `chloe-guest` と、パスの書き換えを一つのスクリプトで扱えるからである。
- **版**：タグを打つまでは `0.1.0~git<日付>.<短いハッシュ>` にする。
- **配り方**：この段階では `build/deb/` にファイルを作るところまでにする。CI と apt のリポジトリは作らない。

### 進め方

1. **12a 既定を systemd に**：`deploy/` の設定の例を `kind = "systemd"` にし、状態の置き場所をそろえる。`chloe-runner-start` が同じディレクトリの Firecracker を使えるようにする。
2. **12b パッケージを作る**：`packaging/deb/` に、ビルド用のコンテナ、パッケージごとの control と maintainer script、`build.sh` を置く。lintian で検査する。
3. **12c 確かめる**：Ubuntu 24.04 と 26.04 の systemd を動かす特権コンテナに `apt install` で入れ、段階 11 と同じ確認を通す。更新（版を上げて入れ直す）で動いているワークスペースが止まらないこと、削除と purge のあとに何が残るかを確かめる。shigure にも入れて確かめる。
4. **12d 文書**：インストールの文書を、deb で入れる手順を先にして書き直す。手で置く手順は別の方法として残す。

### 結果（2026-10-18）

`packaging/deb/test.sh` の 32 項目が、Ubuntu 24.04 と 26.04 の両方で通った。

- **12a**：`deploy/` の設定の例のランナーを `kind = "systemd"` にし、状態の置き場所を `/var/lib/chloe/workspaces` にそろえた（tmpfiles.d で作る）。
- **12b**：`packaging/deb/build.sh` が Ubuntu 24.04 のコンテナでビルドし、`package.sh` が `dpkg-deb` で四つのパッケージを作る。依存は `dpkg-shlibdeps` で求め、`libc6 (>= 2.39)` などになった。利用者 `chloe` は sysusers.d で作る。maintainer script は、unit を `deb-systemd-invoke` と `deb-systemd-helper` で扱う。lintian の警告は、仮の Maintainer と man のページがないことだけを全体で抑え、Firecracker（static-pie）とゲストのカーネルについての警告は、パッケージの override でそのファイルにだけ当てた。三つのパッケージは合わせて約 15MB、`chloe-guest` は約 360MB になった。
- **12c 確認**：systemd を PID 1 にした Ubuntu の特権コンテナに `apt` で入れ、新しく入れる、ランナーを動かす、版を上げて入れ直す、消す、purge する、を確かめた（`packaging/deb/test.sh`）。途中で次の三つを直した。
  - 同じ apt の実行で polkitd を新しく入れると、D-Bus が利用者 `polkitd` を作る前の設定のままで、polkitd が名前を取れずに終わり、ランナーの unit を起動できなかった。`chloe-common` の postinst で D-Bus の設定を読み直させ、polkit を起動し直させる。
  - VM が動いたままランナーを止めると、SIGKILL で終わった unit が failed になった。`SuccessExitStatus=SIGKILL` を足した。
  - 更新で `chloe-host-net` を restart すると、`Requires=` でたどるランナーまで止まる。`ExecReload=` を足して reload だけを使い、規則の置き直しを一つのトランザクションにした。

  公式の Ubuntu のイメージはサービスの操作を断る `policy-rc.d` を入れているので、確認では消して実際のホストに合わせた。
- **実際のホストでの確認**：段階 11 で使ったホスト（Ubuntu 24.04）で、手で置いたものを片づけてから deb を作って入れ、段階 11 と同じ項目を確かめた。VM を動かしたまま `chloe-guest` を更新すると、動いている Firecracker は消えた古いファイルを開いたまま読み続け、ゲストの中でページキャッシュを捨ててから読み直しても動いた。

残したもの：

- CI で deb を作ることと、apt のリポジトリ。CI で作ることは、あとで GitHub Actions に入れた（`.github/workflows/deb.yml`、成果物として置くだけ）。段階 13 でイメージからエージェントを外したので、タグと手動の実行では `chloe-guest` も作る。apt のリポジトリとリリースへの添付は、版の付け方を決めてからにする。
- 版の付け方。タグを打つ運用を決めたら、`~git` を付けない版にする。
- man のページ。
- Docker でランナーを動かすとき（`kind = "docker"`）に要る `chloe-dev-runner` のイメージは、deb に入れていない。

## 段階 13：ゲストのツールを mise に

ゲストのイメージには、ビルドしたときの Claude Code と、版を決めた Codex を入れていた。
エージェントを更新するにはイメージを作り直す必要があり、ほかのエージェントや言語の処理系は利用者が自分で入れるしかなかった。
イメージにビルドしたときのエージェントが入るので、`chloe-guest` を公開する場所に置けない理由にもなっていた。

### 決めたこと（2026-10-18）

- **mise を入れる**：Claude Code と Codex を外し、[mise](https://mise.jdx.dev/) を入れる。リリースのバイナリを版を決めて取り、minisign の署名と SHA-256 を確かめる。ツールは利用者がホームディレクトリ（ワークスペースのディスク）に入れるので、VM を止めても残り、イメージを作り直さずに更新できる。
- **mise の更新**：mise はイメージに入れてあり、`mise self-update` では更新できない。`/etc/mise/config.toml` で新しい版の問い合わせと警告を止める。
- **PATH**：ログインシェルでは `/etc/profile.d/mise.sh` で mise を有効にする（対話のシェルでは `mise activate`、そうでなければ shims）。`ssh <ホスト> 'コマンド'` は、OpenSSH と同じく `bash -c` で動かしていたので profile を読まなかった。ゲートウェイが `bash -l -c` で動かすように変え、端末を開いたときと同じ設定で動くようにする。profile.d の chloe のスクリプトは何も出力しないので、scp のように出力を使うコマンドを壊さない（利用者が `~/.profile` で出力すると壊れるのは、OpenSSH の `~/.bashrc` と同じである）。
- **フック**：Claude Code と Codex の作業中のフックの設定（`/etc/claude-code/managed-settings.d/`、`/etc/codex/hooks.json`）は残す。利用者が mise で入れれば、そのまま効く。
- **外への通信**：mise はツールの版の一覧を `mise-versions.jdx.dev` から、ツールの多くを GitHub のリリースから取る。既定の規則に `mise-versions.jdx.dev` を足す。

### 結果（2026-10-18）

VM を使う確認は 9 つ、397 項目のうち 396 項目が通った（並べて 85 秒）。あとから `mvp` に、ゲートウェイを通した `ssh <ホスト> 'コマンド'` の PATH に mise の shims が入ることを確かめる項目を足した。
落ちた 1 項目（`node` の、ゲートウェイを起動し直したあとに二つのランナーを引き取ること）は、`node` だけで二回実行すると通った。
並べて実行したときの負荷で待ち時間（10 秒）が足りなかったとみていて、この段階の変更とは関係しない。

- ルートファイルシステムは 2.3GB から 1.6GB になった。
- `smoke` で mise が動くこと、`net` で mise がプロキシを通して（chloe の CA を信頼して）版の一覧を引き、GitHub のリリースからツールを入れられることを確かめる。
- 実際の Claude Code と Codex を動かしていた確認は外した。フックの確認は、設定に書いたコマンドを、エージェントと同じ名前のプロセスから呼び、作業中の印ができて消えることを確かめる形にした。Claude Code と Codex が TLS の検証を通ることと、フックを実際に呼ぶことは確かめなくなった。

## 段階 14：プレースホルダーを入れたファイル

プレースホルダーは VM の環境変数でしか渡せなかった。
apt の `auth.conf.d` や `.netrc` のように、認証情報を設定ファイルから読むツールは、差し替えの規則があってもプレースホルダーを受け取れなかった。

### 決めたこと（2026-10-18）

- **ファイルで渡す**：シークレットの定義に `files`（パス、中身、持ち主、パーミッション）を足す。中身の `{欄の名前}` をプレースホルダーに置き換えて VM に置く。差し替えは今の `inject` と `sign` の規則がそのまま担い、プロキシと方針は変えない。プレースホルダーを送ることを使う意思とみなし、ほかの宛先へ送れば遮断する、という今の約束を保つためである。
- **プロキシが要求に付ける方式は採らない**：規則に合う要求に、要求が何も持っていなくても認証情報を付ける方式も考えた。VM の中のどのプロセスでもその宛先に送れば認証が通り、プレースホルダーがないので持ち出しも見つけられない。クライアントに何も持たせられない場合が出てきたら、`methods` と `paths` で絞れる別の規則として考える。
- **届け方**：起動するときは、環境変数と同じく設定用のドライブ（`guest-files.json`）で渡す。動いているワークスペースでは、controller が guest-agent に送る（`SetFiles`）。guest-agent は、一時的なファイルに書いてから置き換え、置いたファイルの一覧を `/var/lib/chloe/files` に残す。次に受け取ったファイルにないものは消す。
- **設定の書き直し**：動いているランナーの方針を入れ替えるとき、ゲストの環境変数とファイルの設定（`config/`）も書き直す。VM の中から再起動したときに、古いプレースホルダーやファイルに戻らないようにするためである。
- **置けない場所**：`/run/chloe`、`/proc`、`/sys`、`/dev` の下には置かない。VM の利用者は `sudo` を使えるので、ほかの場所を制限しても守れるものはない。
- **パーミッションの既定**：`0644`。プレースホルダーは宛先に束縛されていて漏れても害がない、という環境変数のファイル（`/run/chloe/env`）と同じ扱いにする。

### 結果（2026-10-18）

VM を使う確認は 9 つ、409 項目がすべて通った（並べて 83 秒）。

- `mvp` に、apt の `auth.conf.d` と `~/.netrc` を置くシークレットを登録する項目を足した。`apt-helper download-file`（apt の HTTP の取得方式）と `curl --netrc` が、置いたプレースホルダーを Basic 認証で送り、プロキシが本物に差し替えて httpbin.org の認証を通ることを確かめる。
- 動いているワークスペースでは登録した直後に置かれ、止めて起動し直すと設定用のドライブから置かれ、シークレットを消すと消えることを確かめる。
- ルートを捨てるワークスペースで、ワークスペースのディスクに置いたファイルは、止めているあいだにシークレットを消すと残る（置いたファイルの一覧がルートと一緒に消えるため）。

## 段階 15：Basic 認証のユーザー名の差し替え

`basic-password` はパスワードだけを差し替え、ユーザー名は VM の中のツールが送ったまま残していた。
ユーザー名も秘密にしたい、あるいはパスワードと一緒に入れ替えたいリポジトリでは、本物のユーザー名を VM に置くしかなかった。

### 決めたこと（2026-10-18）

- **ユーザー名は欄にする**：差し替えの規則に `username_field` を足し、シークレットの欄の一つをユーザー名にする。VM にはその欄のプレースホルダーが入り、プロキシが本物に差し替える。定義に平文で書く方式も考えたが、欄にすれば値の更新でユーザー名もまとめて変えられ、VM にも見せずに済む。
- **プレースホルダーのほうだけ差し替える**：Basic 認証のユーザー名とパスワードのうち、プレースホルダーになっているほうを本物にし、もう一方は送られたまま残す。
- **遮断**：ユーザー名のプレースホルダーも、Basic 認証の中を含めて宛先に束縛する。規則の宛先以外へ送れば遮断する。
- **確かめること**：`username_field` は `basic-password` の規則にだけ書け、定義した欄で、`field` とは別の欄でなければならない。

### 結果（2026-10-18）

- `mvp-test.sh`（117 項目）に、ユーザー名とパスワードの欄を持つシークレットを登録し、`curl --user` で送ったプレースホルダーが両方とも差し替わって httpbin.org の Basic 認証を通る項目を足した。

## 段階 16：ワークスペースごとの VM の大きさと停止までの時間

VM の vCPU の数とメモリは、ランナーのスクリプトの既定（4 vCPU、4GiB）で固定だった。
最後の接続が切れてから止めるまでの時間も、ゲートウェイの設定の一つの値をすべてのワークスペースで使っていた。
ビルドの重いリポジトリでは VM が小さすぎ、長く動かしておきたいサーバーは接続を切ると止まった。

### 決めたこと（2026-10-18）

- **ディスクと同じ形**：`workspaces` に `vcpus`、`memory_mib`、`idle_timeout_secs` を足し、NULL ならゲートウェイの設定の既定を使う。既定は `[machine]` と `idle_timeout_secs` に書く。
- **上限は置かない**：ディスクと違い、運用者が決める上限は持たない。Firecracker に割り当てられない値（vCPU が 0 か 32 より多い、メモリが 512MiB より少ない）だけを、変えるときに断る。起動するときに失敗すると、利用者には理由が見えないためである。
- **止めない**：`idle_timeout_secs` が 0 なら、接続がなくても止めない。止めるのは `chloe ws stop` と、ワークスペースを消したときだけになる。
- **大きさは次の起動から**：動いている VM の vCPU とメモリは変えられないので、ディスクと同じく次の起動から効かせる。
- **時間はすぐに効かせる**：停止の予約は、予約するときにワークスペースの時間を読む。変えたときは、接続のない動いているランナーの予約をし直し、今から数える。予約し直さないと、止めないに変えても前の予約で止まる。
- **渡し方**：`RunnerSpec` に `vcpus` と `memory_mib` を足し（古い controller の spec も読めるよう省略可）、ランナーのスクリプトが読む `VCPUS` と `MEM_MIB` で渡す。
- **操作**：`chloe ws machine`、`chloe ws idle`、`chloe ws create` の `--cpus`、`--memory`、`--idle`、管理 API の `vcpus`、`memory_mib`、`idle_timeout`、TUI の `m` で変える。

### 結果（2026-10-18）

VM を使う確認は 10 本、440 項目が通った（`mvp` と `node` は、下の理由で単独で動かし直した結果）。

- `machine-test.sh`（25 項目）を足した。作るときに決めた大きさで VM が起動し（受け付けるいちばん小さい 1 vCPU、512MiB でも起動して Docker が動く）、変えた大きさは動いている VM には効かず次の起動から効くこと、`never` なら止めず、`default` に戻すと止まり、決めた時間でも止まることを確かめる。
- `mvp-test.sh` に、管理 API の PATCH で大きさと止めるまでの時間を変える項目を足した。ワークスペースの情報の JSON に項目が増えたので、作るときの応答を確かめる項目も直した。
- `node` の確認は、すべてを並べて動かしたときに、ゲートウェイの再起動のあとで VM につながらない項目が一度失敗した。単独で動かし直すと通った。

## 段階 17：HTTP のログを TUI とコマンドで見る

`chloe-egress` は、要求ごとのメタデータを各ランナーの `logs/requests.jsonl` に追記している。
しかし、読むにはランナーのホストに入ってファイルを開くしかなかった。
複数台の構成では、ファイルは `chloe-node` のホストにあり、ゲートウェイからも読めない。
遮断された理由や差し替えの有無を利用者が自分で確かめられないので、規則を直すときに手がかりがなかった。
記録にも、応答の大きさとかかった時間がなかった。

### 決めたこと（2026-10-18）

- **記録の型**：要求の記録の型を `chloe-audit` に置き、`chloe-egress` が書くときとゲートウェイが読むときの両方で使う。形式を決める場所を一つにするためである。読むときは、知らない欄を無視し、ない欄を空として読む。古いログには後から足した欄がなく、これからも欄が増えるからである。
- **応答の大きさと時間**：`response_bytes`（応答の本文のバイト数）と `duration_ms`（要求を受けてから応答の本文を流し終えるまで）を足す。本文を数えるため、上流へ送った要求は、応答の本文を流し終えたか途中で切れたときに記録する。ストリーミングの応答（SSE など）は、終わるまでログに現れない。遮断した要求は、これまでどおりすぐに記録する。
- **末尾だけを読む**：ログには大きさの上限がないので、ファイルの末尾から決めた行数（既定 200、上限 2000）だけを読み、読むバイト数も 1MiB までにする。ローテーションはこの段階では扱わない。
- **読む場所**：`RunnerBackend` に、ランナーのログの末尾を読む操作を足す。同じホストに置く実装（Docker と systemd）は状態のディレクトリのファイルを読み、`chloe-node` は `GET /v1/runners/{key}/requests` で返す。ランナーが止まっていても読める（ログは状態のディレクトリに残る）。
- **見る人**：ワークスペースに入れる人なら見られる。共有ワークスペースの HTTP のログはワークスペース単位で、誰の要求かは区別しない（[計画](research-and-plan.md)のとおり）。読むだけなので、監査ログには残さない。
- **操作**：`chloe ws log NAME [--lines N] [--blocked]`、管理 API の `GET /v1/workspace-requests/{name}?lines=`（`/v1/workspaces/{name}` の `name` は `/` を含むので、規則と同じく別のパスにする）、TUI の Workspaces タブの `l` で見る。TUI では一覧を開き、`Enter` で一件の欄をすべて出し、`f` で絞り込み（すべて、遮断、差し替え、中継のみ）を切り替え、`r` で読み直す。自動の更新はしない。

### 結果（2026-10-18）

VM を使う確認は 10 本、452 項目が通った。

- `mvp-test.sh` に 10 項目を足した。応答の大きさとかかった時間が記録に入ること、`chloe ws log` で差し替えた要求と遮断した要求（`--blocked`）が見えること、止まったワークスペースのログも見えること、メンバーでないワークスペースのログは見えないこと、管理 API で読めて行数の範囲外を断ることを確かめる。
- `node-test.sh` に 2 項目を足した。二つの `chloe-node` に置いたランナーのログを、ゲートウェイがそれぞれのホストから読めることを確かめる。
- TUI の一覧、絞り込み、一件の詳細は、Rust のテストで確かめる。

## 段階 18：エージェントからの依頼（通信の許可と質問）

VM の中のエージェントは、許可リストにない宛先に遮断されると、そこで止まるか別の手を探すしかなかった。
利用者に何かを尋ねたいときも、端末の前に人がいなければ答えが来ない。
エージェントを無人で動かすには、エージェントが VM の中から人に依頼を出し、答えを待てる経路が要る。
依頼の届け先は、まず管理の TUI とし、あとで Slack などにも送れるようにする。

### 決めたこと（2026-10-19）

- **依頼の種類**：通信の許可（宛先のホスト、必要ならメソッドとパス、理由）と、質問（文、選択肢、理由）の二つ。どちらも一件ごとに ID を持ち、`pending` から `allowed`、`denied`、`answered`、`expired`、`cancelled` のどれかになる。
- **VM からの経路**：`chloe-egress` が `ask.chloe.internal`（`ca.chloe.internal` と同じく外には存在しない名前）への要求を自分で受け、ランナーごとの問い合わせ用ソケット（本物の値の問い合わせと同じもの）でコントロールプレーンへ送る。どのワークスペースの依頼かはソケットで決まるので、VM にトークンを置かない。複数台の構成では、`chloe-node` がこれまでどおり `/internal/v1/broker` へ中継し、そのホストに置いたランナーかを確かめる。vsock を VM から開く方式も考えたが、ランナーの三つの実装と `chloe-node` の両方に待ち受けを足すことになる。
- **問い合わせの形**：問い合わせの一行の JSON を、本物の値（`{"secret": ...}`）と依頼（`{"ask": ...}`）で分ける。プロキシの問い合わせの待ち時間（10 秒）を越えないよう、依頼は「出す」「状態を見る」「取り下げる」の短い問い合わせにし、答えを待つのは VM の中の側が状態を見直して行う。
- **残す場所**：依頼はデータベース（`asks`）に残す。ゲートウェイを起動し直しても、答えを待つ依頼は消えない。ワークスペースを消すと依頼も消える。
- **期限**：既定は 24 時間で、エージェントが短くできる。期限を過ぎた依頼は `expired` として扱い、答えられない。
- **VM を止めない**：答えを待つ依頼があるワークスペースは、作業中のエージェントと同じく、接続がなくなっても止めない。作業中のエージェントの上限（12 時間）は依頼には当てず、依頼の期限で終わる。
- **重ねて出さない**：同じワークスペースで、同じ宛先、メソッド、パスの通信の許可を待っていれば、新しく作らずにその ID を返す。答えを待つ依頼は、ワークスペースごとに 20 件までにする。
- **VM から来た文**：宛先、質問、選択肢、理由は VM の中のプロセスが書くので、長さを限り（質問と理由は 4000 文字、選択肢は 10 個まで各 200 文字）、改行以外の制御文字を除いてから残す。宛先は規則の `hosts` と同じ形でなければ断る。
- **承認の効果**：通信の許可を承認すると、ワークスペースの規則（`workspace_policies`）の最後に、その宛先を許す規則（名前は `ask-<ID>`）を足し、動いているランナーに方針を送り直す。上の層の規則が遮断していれば、足しても通らない（今の重ね方のとおり）。取り消すときは、規則の画面で消す。
- **答えられる人**：通信の許可は、ワークスペースの規則を変えられる人（`can_manage_workspace_policy`）だけが承認でき、断れる。個人の設定を許していないゲートウェイでは、個人のワークスペースの通信の許可は承認できない（断ることはワークスペースに入れる人ならできる）。質問には、ワークスペースに入れる人なら誰でも答えられる。答えは一度だけで、先に答えたものが残る（あとで Slack から答えるときも同じ）。依頼を出したことと答えたことは監査ログに残す。
- **見る人**：ワークスペースに入れる人は、そのワークスペースの依頼を見られる。
- **届け先の広げ方**：controller が依頼の出来事（出た、答えた、取り下げた）を流し、TUI はそれを受けて画面を更新する。Slack などの届け先は、同じ出来事を受けて送り、そこから来た答えを TUI と同じ答えの処理に渡す形で足す。この段階では TUI、`chloe` コマンド、管理 API だけを作る。
- **人の側の操作**：`chloe inbox`（一覧）、`chloe inbox show ID`、`chloe inbox allow ID`、`chloe inbox deny ID [MESSAGE]`、`chloe inbox answer ID TEXT`、管理 API の `GET /v1/asks`、`GET /v1/asks/{id}`、`POST /v1/asks/{id}/answer`、TUI の Inbox タブ。Inbox タブは、ほかのタブと違い、依頼が出たり答えられたりすると自動で読み直し、タブの名前に答えを待つ件数を出す。
- **エージェントの側の入口**：VM に `chloe-ask` を入れる。`chloe-ask network HOST [--method M] [--path P] [--reason R]` と `chloe-ask question TEXT [--option O] [--reason R]` は、答えが来るまで待ち、答えを標準出力に出す（承認か答えなら 0、断られたら 1、期限切れや失敗なら 2 で終わる）。`chloe-ask mcp` は標準入出力の MCP のサーバーで、`request_network_access`、`ask_user`、`wait_for_answer` のツールを持つ。MCP のツールは決めた時間だけ待ち、それまでに答えがなければ ID と `pending` を返して、`wait_for_answer` で待ち直させる。クライアントのツールの待ち時間の上限に当たらないようにするためである。
- **待つ時間**：MCP のツールの一回の呼び出しは、既定で 55 分まで待つ。Codex はツールの待ち時間が既定で 60 秒、Claude Code は応答のない時間が 30 分で打ち切るので、登録するときにサーバーごとの待ち時間（Codex の `tool_timeout_sec`、Claude Code の `timeout`）を 1 時間にする。短く区切って待ち直させると、待つあいだにエージェントがツールを呼ぶ回数が増え、そのぶん文脈を使うためである。
- **MCP のサーバー**：公式の Rust SDK（`rmcp`）で書く。`initialize` で始める版（2025-11-25 まで）と新しい版（2026-07-28）の両方を話し、呼び出しの取り消しと進み具合の知らせも SDK に任せる。手で書くとバイナリは 2.6MB で済むが（`rmcp` では 5.7MB）、版が変わるたびに追いかけることになる。
- **エージェントへの登録**：ログインシェルの profile で `chloe-ask register` を呼び、利用者の設定（Claude Code の `~/.claude.json` の `mcpServers`、Codex の `~/.codex/config.toml` の `[mcp_servers.chloe]`）に、まだなければ足す。一度足したことを `~/.config/chloe/registered` に残し、利用者が外したら足し直さない。`/etc/claude-code/managed-mcp.json` は、置くと利用者がほかの MCP のサーバーを使えなくなるので使わない。Claude Code の権限の確認（`PermissionRequest` のフック）を依頼として流すのは、次の段階にする。
- **遮断の応答で知らせる**：プロキシが遮断したときの 403 の本文に、`chloe-ask network <ホスト>` で許可を頼めることを書く。エージェントがツールを知らなくても、遮断された応答から辿れるようにするためである。

### 進め方

1. `chloe-controller`：`asks` の表、依頼を出す、状態を見る、取り下げる、一覧、答える処理と、依頼の出来事の流れ。問い合わせの一行に `ask` を足す。止める前に、答えを待つ依頼も作業中として数える。
2. `chloe-policy` と `chloe-egress`：`ask.chloe.internal` を受け、問い合わせ用ソケットへ送る。遮断の応答に案内を足す。ランナーの起動のスクリプトの名前の解決に `ask.chloe.internal` を足す。
3. `chloe-gateway`：`chloe inbox`、管理 API、TUI の Inbox タブ。
4. `chloe-ask`：CLI と MCP のサーバー。ルートファイルシステムに入れ、Claude Code と Codex に登録する。
5. 確かめる：判断（答えられる人、重ねて出さない、期限、止めないこと、一度だけ答えること）は Rust のテストで、VM の中から依頼を出して TUI 以外の入口で答え、宛先に届くようになることは `mvp-test.sh` で確かめる。

### 結果（2026-10-19）

VM を使う確認は 10 本、473 項目が通った。

- `mvp-test.sh` に 21 項目を足した。VM の中で `chloe-ask` で通信の許可と質問を出し、`chloe inbox` で承認し、答え、断ると、待っていた `chloe-ask` がそれぞれの終了コードと答えで終わること、承認した宛先に届き、ワークスペースの規則に `ask-<ID>` が足されること、同じ宛先の依頼は同じ ID になること、メンバーでない人には見えないこと、二度は答えられないこと、ログインで Claude Code と Codex の設定に MCP のサーバーが足され、`tools/list` に答えることを確かめる。管理 API の一覧と答えの断り方も確かめる。
- 答えられる人、重ねて出さないこと、期限、依頼を待つあいだランナーを止めないこと、ほかのワークスペースの依頼に触れないこと、TUI の Inbox タブ、MCP のツールの呼び出しと `pending` での戻りは、Rust のテストで確かめる。
- **名前を引かずにつなぐ**：`chloe-ask` は musl でビルドしており、musl の名前の解決は、dnsmasq が AAAA に NXDOMAIN を返すと A があっても失敗した。ランナーは VM からの 80 番への接続を宛先によらずプロキシに渡すので、`chloe-ask` は既定の経路のゲートウェイにつなぎ、`Host` で `ask.chloe.internal` を名乗る。名前は curl などから使うために残す。
- **遮断の案内が届きにくい**：許可リストにない名前は VM の DNS で引けないので、たいていのツールは 403 の本文（`chloe-ask network` の案内）を受け取る前に名前の解決で失敗する。MCP のサーバーの説明に、引けない名前も許可を頼めることを書いた。引けない名前をプロキシの宛先として答えれば案内が届くが、DNS の許可リストの扱いを変えるので、この段階では変えない。
- TUI の `app.rs` が 2500 行を超えたので、HTTP のログ、Inbox、Rules、ワークスペースのフォーム、フォームや確かめる窓を別のファイルに分けた（動きは変えていない）。

## 段階 19：許可リストにない名前もプロキシへ向ける

VM の DNS は、規則にある名前だけを上流に問い合わせ、ほかの名前には NXDOMAIN を返していた。
そのため、許可リストにない宛先へ送ろうとしたツールは、プロキシの 403（`chloe-ask network` で許可を頼めるという案内）を受け取る前に、名前の解決で失敗していた。
エージェントには、遮断されたことも、許可を頼めることも伝わらなかった（[段階 18 の結果](#結果2026-10-19)）。

### 決めたこと（2026-10-19）

- **作り物の答え**：proxy モードの dnsmasq は、規則にない名前の A に、プロキシのアドレス（`172.29.0.1`）を答える。規則にある名前は、これまでどおり上流に問い合わせる。VM からの 80 番と 443 番は宛先のアドレスによらずプロキシに届き、プロキシは SNI と `Host` で判定するので、規則にない名前への要求は 403 になり、案内が届く。
- **上流には問い合わせない**：作り物の答えは dnsmasq がその場で返す。規則にない名前を上流に送らないので、DNS の問い合わせで情報を持ち出せない点は変わらない。
- **承認のあとも古い答えでよい**：VM に作り物の答えが残っていても、その接続はプロキシに届き、プロキシが上流の宛先を自分で引いてつなぐ。承認した宛先には、答えが切れるのを待たずに届く。
- **作り物を答えない名前**：一語だけの名前（docker compose のサービス名など）と、`.local`、`.internal`、`.lan`、`.home.arpa` は、これまでどおり NXDOMAIN にする。外にない名前に答えると、見つからないことを前提にしたツールの動きが変わるためである。`ca.chloe.internal` と `ask.chloe.internal` は `--host-record` が先に答える。
- **AAAA**：dnsmasq は、作り物の答えを返す名前の A 以外の問い合わせ（AAAA など）に REFUSED を返す。glibc、musl、systemd-resolved、Go の名前の解決が、REFUSED の AAAA があっても A でつなげることを VM の中で確かめる。つなげないものがあれば、空の答えを返す仕組みを足す。
- **遮断を早く知らせる**：VM から 80 番と 443 番のほかへの接続は、捨てずに断る（TCP は RST、ほかは ICMP）。作り物の答えでプロキシのアドレスに SSH などでつなごうとしたとき、タイムアウトまで待たずに失敗させるためである。規則にある名前の本物のアドレスへの、ほかのポートの接続も同じにする。
- **切り替えは設けない**：すべてのワークスペースで作り物の答えを返す。新しい外への経路はできず、DNS の問い合わせを外に出さない点も保つので、従来の動きを選べるようにする理由が薄い。分けると、確かめる組み合わせも増える。
- **glibc にはしない**：ゲストのバイナリは musl のままにする。glibc でビルドすると、ビルドする環境の glibc がゲスト（Ubuntu 26.04、2.43）より新しいときに VM の中で動かない。guest-agent は起動の早い段階からシェルと exec の経路になるので、何にも依存しない静的なバイナリにしておく。musl で困ったのは AAAA の NXDOMAIN だけで、`--host-record` で直した。

### 進め方

1. ランナーの起動のスクリプトの dnsmasq に、作り物の答えと、作り物を答えない名前を足す。ランナーのネットワークの規則で、捨てていた接続を断るようにする。
2. 確かめる：規則にない名前がプロキシのアドレスに引け、403 と案内が届くこと、作り物を答えない名前が NXDOMAIN のままであること、ほかのポートへの接続がすぐに失敗すること、glibc、musl（コンテナの中）、Go（`docker pull`）が REFUSED の AAAA でもつなげることを、`net-test.sh` と `systemd-test.sh` で確かめる。
3. `chloe-ask` の MCP の説明と、文書の「許可リストにない名前は引けない」を直す。

### 結果（2026-10-19）

VM を使う確認は 10 本、482 項目が通った。

- `net-test.sh` に 8 項目を足した。規則にない名前がプロキシのアドレスに引け、名前のまま送った要求に 403 と `chloe-ask network` の案内が届くこと、一語だけの名前と `.local`、`.internal` が引けないこと、80 番と 443 番のほかへの接続が、プロキシのアドレスにも本物のアドレスにもすぐ断られることを確かめる。
- **AAAA の REFUSED は困らなかった**：systemd-resolved を通した glibc（`getent`、curl）、コンテナの中の musl の curl、Go の dockerd（`docker pull` で、規則にないレジストリが名前の解決ではなく 403 で失敗する）が、どれも A でプロキシに届いた。空の答えを返す仕組みは足さなかった。
- **プロキシの待ち受けのポートに直に届いた**：規則にない名前がプロキシのアドレスに引けるようになり、VM からそのアドレスの 8080 番（プロキシの待ち受け）に直に送ると、プロキシが受けていた。方針で判定するので抜け道ではないが、VM が 80 番と 443 番に送った接続だけを受けるように、接続の元の宛先のポートを見るようにした。
- **forward では断れなかった**：ランナーの namespace は転送をしないので、本物のアドレスへの接続はカーネルが forward の前に捨て、`reject` の規則に届かなかった。VM からの TCP と UDP をすべて手元に向けてから、input で断るようにした。
- 規則にない宛先が名前の解決で失敗することを前提にしていた項目（`github-test.sh` の 6 項目、`systemd-test.sh` の 3 項目、`mvp-test.sh` の 1 項目）を、403 とプロキシのアドレスを確かめる形に直した。
- dnsmasq の引数とネットワークの規則はランナーの起動のスクリプトにあるので、動いているランナーには、起動し直したときから効く。

## 段階 20：Web の画面（Inbox とワークスペースの状態）

エージェントからの依頼に答える入口は、管理の TUI、`chloe inbox`、管理 API の三つで、どれも SSH の端末かトークンを持つ HTTP のクライアントを要する。
エージェントを無人で動かすと、依頼はいつ出るか分からず、そのとき手元に端末があるとは限らない。
SSH を使わず、スマートフォンのブラウザからでも、依頼を知って答え、ワークスペースでエージェントが動いているかを見られる入口が要る。
この段階では、ブラウザでのログイン、依頼の一覧と答え、ワークスペースの状態の画面を作る。
Web の端末、HTTP のログ、規則とシークレットの画面は、同じ認証とイベントの流れの上に、あとの段階で足す。

### 決めたこと（2026-10-23）

- **ログイン**：GitHub App があれば、GitHub の Web のフロー（OAuth の認可コードとコールバック）でログインする。Device Flow と違い、App の client secret とコールバックの URL が要るので、`github-app.toml` に `client_secret` を、ゲートウェイの設定に Web の公開 URL を足す。`client_secret` は省けるようにし、省いたときは Web のフローだけを使わない（Device Flow のログインはこれまでどおり client secret を送らない）。コードと交換した利用者のトークンは、`GET /user` でログイン名を知るために一度だけ使い、残さない。GitHub App のないゲートウェイでは、SSH の `chloe web login` が出す一度だけ使える URL（期限 5 分）でログインする。スマートフォンで開きやすいよう、端末に QR コードも出す。どちらでも、ログインできる人と権限は SSH と同じにする（`is_allowed` と、ワークスペースごとの権限の判断を使い回す）。
- **セッション**：ログインしたら、ランダムなセッションの ID を cookie（`HttpOnly`、`SameSite=Lax`）で渡し、データベース（`web_sessions`）にはハッシュ、ログイン名、期限（既定 14 日）だけを置く。要求のたびに、API のトークンと同じく、利用者がまだログインできるかを確かめる。ログアウトと `chloe web sessions`、`chloe web revoke ID` でセッションを消せる。
- **TLS は求めない**：管理 API と同じく、証明書がなければ HTTP で待ち受ける。手前の TLS を終端するリバースプロキシに任せる構成があるので、ゲートウェイの待ち受けが HTTP であることからは、ブラウザとのあいだが平文かを判断できないからである。公開 URL が `https://` なら cookie に `Secure` を付ける。
- **API を共用する**：画面は管理 API（`/api/v1/*`）を呼ぶ。API の認証は Bearer のトークンか、セッションの cookie のどちらかを受ける。cookie で来た要求は、GET 以外では `Origin` が公開 URL と一致しなければ断る（CSRF の対策。Bearer では要らなかった）。監査ログには `via = "web"` とセッションの ID を残す。
- **cookie ではトークンを作らせない**：cookie で来た要求には、API のトークンを作る `POST /api/v1/tokens` を断る。画面に XSS があったとき、期限のあるセッションから、期限のないトークンを作られて持ち出されるのを防ぐためである。シークレットの登録も、この段階の画面では扱わないので、cookie では断る。
- **出来事の流れ**：`GET /api/v1/events` で、依頼が出た、答えた、取り下げたという出来事（`AskEvent`）を SSE で流す。利用者が入れるワークスペースの出来事だけを送る。画面はこれを受けて読み直す。TUI の Inbox と同じ出来事を受けるので、あとで Slack などの届け先を足すときも同じ形になる。トークンでも受けられるので、外のプログラムも依頼を待てる。
- **ワークスペースの状態**：一覧に、答えを待つ依頼の数（`pending_asks`）を足す。データベースから数えるだけなので、いつも返す。エージェントが作業中か（`busy`）は、`GET /api/v1/workspaces?status=true` のときだけ足す。動いているランナーの guest-agent に、停止の判断と同じ問い合わせを並べて送り、2 秒で答えがなければ不明（`null`）にする。いつも問い合わせると、`chloe ws list` や TUI など、作業中かを使わない一覧まで遅くなるからである。一覧を開くたびに VM に問い合わせるので、画面は自動では読み直さない。
- **経路をまとめる**：ゲートウェイが処理する経路は `/api` の下に置き、それ以外は画面（SPA）に任せる。管理 API は `/v1` から `/api/v1` に移し、ログインの経路は `/api/auth`（GitHub への送り出しとコールバック、`chloe web login` のコードの受け口、ログアウト、使えるログインの方法）に置く。画面のルートとゲートウェイの経路がぶつからず、リバースプロキシと Service Worker では `/api` だけを分ければ済む。管理 API の利用者は、パスを `/api/v1` に変える必要がある。
- **画面の作り**：React と Mantine で SPA として書き、Vite でビルドする（`web/`、pnpm）。あとで足す Web の端末（xterm.js）や規則の編集では画面の状態が増えるので、部品の揃ったライブラリの上に置く。ルーティングは React Router、API の呼び出しは TanStack Query で行う。スマートフォンの幅で使えることを先に確かめる。
- **API の型**：管理 API のスペックを OpenAPI で出す。Rust の側は `utoipa` で、ハンドラーに付けた注釈からスペックを作る。ルートは axum のまま書く。`utoipa-axum` はルートとスペックを同時に作れるが、ワークスペースの名前に使う `{*name}`（`/` を含む名前を受ける）をスペックのパスにできないからである。スペックではパスの引数を `{name}` とし、クライアントは `/` を `%2F` にして送る。`chloe-gateway openapi` でスペックを書き出してリポジトリに置き（`web/openapi.json`）、画面の型は `openapi-typescript` で作って `openapi-fetch` で呼ぶ。書き出したスペックがコードとずれていないことは Rust のテストで確かめる。SSE の出来事は OpenAPI で表しきれないので、出来事の型だけをスペックに入れる。
- **配る形**：ビルドした画面はバイナリに埋め込まず、deb に入れてファイルから出す（`[api] web_root`、deb では `/usr/share/chloe/web`）。画面だけを入れ替えられ、Rust のビルドに Node.js を持ち込まずに済む。知らないパスには `index.html` を返す。`index.html` はキャッシュさせず、名前にハッシュの付いたファイルは長くキャッシュさせる。deb のビルドの環境に Node.js と pnpm を足す。
- **PWA**：ホーム画面に置いて開けるよう、PWA にする（`vite-plugin-pwa`）。Service Worker は自分で書く形（`injectManifest`）にして、あとでプッシュ通知を足せるようにする。前もってキャッシュするのは画面の殻だけで、`/api` の応答はキャッシュしない。
- **入れないもの**：ブラウザへのプッシュ通知（Service Worker と VAPID の鍵が要る）、Web の端末、ポート転送の代わり（VM の中のサーバーをブラウザに見せるには、VM へ向かう逆向きのプロキシと、その認証が要る）は、この段階に入れない。
- **VM から届かない**：Web の画面は管理 API と同じ待ち受けで出す。VM からはプロキシの許可リストを通らなければ届かず、`*.chloe.internal` の名前にも Web の画面を割り当てない。cookie はブラウザにしかないので、利用者が許可リストにゲートウェイを足しても、VM から画面の操作はできない。

### 進め方

1. `chloe-gateway`：`web_sessions` の表、cookie での API の認証と `Origin` の確認、`chloe web login`、`chloe web sessions`、`chloe web revoke`。
2. `chloe-github` と `chloe-gateway`：GitHub の Web のフロー（認可の URL、コールバック、コードとトークンの交換）。
3. `chloe-gateway`：`GET /api/v1/events` と、ワークスペースの一覧の `pending_asks` と `busy`。経路を `/api` の下に移し、`web_root` の画面を出す。
4. `chloe-gateway`：`utoipa` でスペックを出し、`chloe-gateway openapi` で書き出す。
5. `web/`：Vite、React、Mantine、React Router、TanStack Query、`openapi-fetch`、PWA の土台と、ログイン、Inbox、ワークスペースの状態の画面。
6. `packaging/deb`：画面をビルドして chloe-gateway の deb に入れる。
7. 文書：`github-app.md`（App の設定のコールバックの URL と client secret の作り方）、`configuration.md`（`client_secret` と公開 URL）、`api.md`（cookie での認証、`Origin` の確認、cookie で断る操作、`/api/v1/events`、`status=true`）、`usage.md`（Web の画面と `chloe web`）。
8. 確かめる：セッションの期限と失効、ログインできなくなった利用者の cookie が断られること、`Origin` の違う要求と cookie でのトークンの作成が断られること、見えないワークスペースの出来事が流れないことは Rust のテストで確かめる。VM の中から出した依頼が `/api/v1/events` に流れ、cookie で答えると `chloe-ask` が終わることは、`mvp-test.sh` で確かめる（`chloe web login` の URL でセッションを作り、ブラウザの代わりに `Cookie` のヘッダーを付けた curl で、ループバックの HTTP の API を呼ぶ）。

### 結果（2026-10-23）

`mvp-test.sh` は 168 項目、deb の確認（`packaging/deb/test.sh`）は 24.04 で 34 項目が通った。
26.04 の deb の確認は、下の `blocked-host` を直す前に 34 項目のうち 33 項目が通り、直したあとには回していない。

- `mvp-test.sh` に 16 項目を足した。`chloe web login` のコードでセッションを作れて二度は使えないこと、`Origin` のない要求と cookie でのトークンの作成が断られること、VM の中から出した依頼の出来事がメンバーの SSE にだけ届くこと、cookie で答えると待っていた `chloe-ask` が終わること、ログアウトしたセッションが断られることを確かめる。画面のファイルの代わりに置いた `index.html` で、ないパスに `index.html` を返すことと、`/api` と `/assets` の知らないパスが 404 になることも確かめる。
- deb の確認に 2 項目を足した。deb に入れた画面を、入れたゲートウェイが出すことを確かめる。
- **Rust のテストに置かなかったもの**：`Origin` の確認、cookie で断る操作、見えないワークスペースの出来事を流さないこと、ログインできなくなった利用者の cookie を断ることは、この段階の進め方では Rust のテストで確かめるとしていた。ハンドラーがゲートウェイの全体（`Shared`）を要し、偽のものを組めないので、前の三つは `mvp-test.sh` で確かめた。最後の一つは、トークンと同じ判断（`is_allowed`）を通ることをコードで確かめただけである。Rust のテストは、セッションと一度だけのコードの保存、公開 URL と `Origin` と cookie の扱い、GitHub のコードの交換（偽の GitHub を相手に）を確かめる。
- **GitHub のログインは本物で確かめていない**：コードの交換は偽の GitHub を相手にしか確かめていない。ブラウザでの確認は、`chloe web login` のログインで、Playwright の Chromium を使って手で行った（ログイン、Inbox、選択肢で答える、通信の許可を承認すると `ask-<ID>` の規則が足される、ワークスペースの状態。コンソールに CSP の違反は出なかった）。
- **管理 API のパスが変わった**：`/v1` を `/api/v1` に移したので、これまでのトークンでの呼び出しはパスを変える必要がある。
- **`utoipa-axum` を使わなかった**：`{*name}` をスペックのパスにできないので、ルートは axum のまま書き、スペックは `utoipa` の注釈から作った（[決めたこと](#決めたこと2026-10-23)）。
- **`/assets` の古いファイル**：はじめは `/assets/` のないファイルにも `index.html` を返しており、長くキャッシュさせる名前で HTML を返していた。版を上げたあとに古い画面が古いファイルを求めると、HTML を JavaScript としてキャッシュしてしまうので、`/assets/` では 404 を返すようにした。
- **作業中の印**：印は `<ツール>-<セッションの ID>` なので、画面ではツールごとの数（`claude ×2`）にまとめて出す。
- **deb の確認の古い項目**：`blocked-host` は、許可リストにない名前が引けないことを前提にしていた（`curl` が失敗すれば遮断とみなす）。段階 19 で名前がプロキシに引けるようになり、`curl` が 403 を受けて成功していたので、403 を確かめる形に直した。段階 19 のときに直した項目に、この確認は入っていなかった。

## 段階 21：画面の構成

段階 20 の画面は、ルートと部品を種類ごとのフォルダ（`routes/`、`components/`）に並べ、依頼の出来事の受け方とナビゲーションを画面の枠に直に書いていた。
このあと Web の端末、HTTP のログ、規則の編集、トークンと設定の画面を足すと、一つの機能のファイルが散らばり、枠を機能ごとに書き換えることになる。
画面はすべて一つのバンドルに入っており、xterm.js やエディターを足すと、Inbox を開くだけでも重くなる。
機能を足しても崩れにくい構成に、画面が小さいうちに移す。

### 決めたこと（2026-10-23）

- **機能ごとのフォルダ**：`web/src` を、`app`（起動と枠）、`routes`（ルートの定義）、`features/<機能>`（その機能の画面、API の呼び出し、出来事の扱い）、`shared`（機能をまたぐ API のクライアント、出来事の配り手、部品、小さな関数）に分ける。Feature-Sliced Design のように層まで決めることはしない。今の規模では、機能と共有の二つで足りるからである。
- **依存は一方向**：`app` と `routes` は `features` の入口（`index.ts`）だけを、`features` は `shared` だけを使う。機能どうしは互いを使わず、要るものは `shared` に上げる。`shared` は機能を知らない。この向きは oxlint の `no-restricted-imports` で強制する。
- **TanStack Router**：ルーターを React Router から TanStack Router に替え、TanStack Query と揃える。ルートと検索パラメーター（`/login?error=`、`/login/link?code=`）に型が付き、ルートの読み込み（`loader`）で TanStack Query のキャッシュを満たせる。ファイルでルートを書き（`web/src/routes`、Vite のプラグインが `routeTree.gen.ts` を作る）、ルートごとにコードを分ける（`autoCodeSplitting`）。ルートのファイルは薄く保ち、中身は機能のフォルダに置く。ログインの確認は、枠のルート（`_app`）の `beforeLoad` で `/api/v1/me` を確かめて行う。
- **機能が自分を申告する**：各機能は入口から、ナビゲーションに出す項目と、どの出来事でどのクエリを読み直すかを書き出す。枠はそれを集めて組む。機能を足すときに、枠の中身を書き換えずに済む。
- **出来事は一本の SSE で受けて配る**：`shared` が EventSource を一つだけ持ち、出来事の名前（今は `ask` と `lagged`）ごとに、機能が登録した処理に渡す。ブラウザは同じサーバーへの接続の数に上限があるので、機能ごとに張らない。サーバーの出来事の種類は、機能を足すときに名前で足す。
- **ナビゲーション**：スマートフォンの幅では下に、広い画面では左に並べる。上のタブは、機能が五つを超えると収まらない。
- **lint と整形**：oxlint と oxfmt を使う（Oxc）。Rust の側の `cargo fmt` と `cargo clippy` と同じく、速く、設定が少ない。
- **テスト**：Vitest と Testing Library で部品を、MSW で偽の API を相手に画面を確かめる。偽の API の手続きは `openapi-msw` で、`web/openapi.json` から作った型に合わせて書き、スペックと食い違えば型の検査で落ちるようにする。ブラウザで本物のゲートウェイを相手にする確認は、`mvp-test.sh` と手の確認に任せる。

### 進め方

1. `web/` に TanStack Router、oxlint、oxfmt、Vitest、MSW を入れ、今の画面を新しい構成に移す（見た目と動きは変えない）。
2. 出来事の配り手、ナビゲーションの申告、下と左のナビゲーションを作る。
3. 部品と画面のテストを書く。`pnpm lint`、`pnpm format --check`、`pnpm test` を足し、文書の開発の手順を直す。

### 結果（2026-10-23）

Vitest のテストは 13 本が通った（依頼への答え方 5 本、一覧 3 本、ワークスペースの状態 1 本、出来事の配り方 2 本、小さな関数 2 本）。
`pnpm lint`、`pnpm format:check`、`pnpm typecheck`、`pnpm build` も通った。
本物のゲートウェイを相手に、Playwright の Chromium で、スマートフォンの幅と広い画面（暗い配色）を手で確かめた（ログイン、`?all=true` の切り替え、下と左のナビゲーション、知らないパスから Inbox への移動）。
VM を使う確認は、この段階ではゲートウェイを変えていないので回していない。

- **依存の向きの確認**：機能から別の機能、`shared` から機能、枠から機能の中身を使う import を置くと、`pnpm lint` がそれぞれ誤りにすることを確かめた。
- **バッジは部品で申告する**：はじめはナビゲーションの数を、機能がフックとして申告していた。値として受け渡したフックを呼ぶことになり、フックの決まり（毎回同じものを呼ぶ）を lint が指摘したので、数を描く部品（`badge`）を申告する形にした。
- **見えない側のナビゲーションは描かない**：Mantine の AppShell で左のナビゲーションを畳むと、画面の外に残ってリンクにフォーカスが移る。幅に応じて、左と下のどちらか一方だけを描くようにした。
- **ルートごとのコードの分割**：ログイン、Inbox、ワークスペースの画面が別のファイルになった。最初の画面が読み込むのは、枠と開いた画面の分だけになる。
- **テストで分かったこと**：openapi-fetch は作ったときの `fetch` を持つので、テストで MSW が差し替えた `fetch` を使えなかった。呼ぶときに探すようにした。Mantine の畳む部品（`Collapse`）は jsdom の中で開かないので、拒否の言葉の欄は、出すときだけ描く形にした（閉じているあいだは支援技術からも見えない）。jsdom にない `matchMedia`、`ResizeObserver`、`document.fonts` はテストの準備で補う。

## 段階 22：Web の端末

段階 20 の画面では、依頼に答え、エージェントが作業中かを見られるが、VM の中で何かをするには SSH の端末が要る。
エージェントが止まっている理由を確かめる、エージェントに続きを頼む、といった操作は、依頼に答えるのと同じく手元のスマートフォンからしたいことが多い。
この段階では、ブラウザから、SSH でシェルを開いたときと同じようにワークスペースの端末を使えるようにする。

### 決めたこと（2026-10-23）

- **SSH と同じシェル**：画面で端末を開くと、SSH で端末を割り当ててシェルを開いたとき（`ssh -t`）と同じく、guest-agent にログインシェルを起動させ、入出力を中継する。ワークスペースが止まっていれば起動し、端末を開いているあいだは止めない（`controller.open` のセッションを持つ）。閉じると、SSH の接続を切ったときと同じくシェルは終わる。端末の種類は `xterm-256color` にする。
- **経路**：`GET /api/v1/workspace-terminal/{name}?cols=&rows=` を WebSocket に切り替える。axum の `{*name}` は最後にしか置けないので、`workspace-policies` と同じく、ワークスペースの名前を最後に置く。最初の大きさは、シェルを起動するときに要るので、クエリで渡す。
- **やりとりの形**：バイナリのフレームは、そのまま端末の入力と出力にする。テキストのフレームは JSON で、画面からは大きさの変更（`{"type":"resize","cols":..,"rows":..}`）、ゲートウェイからは起動を待っていること（`{"type":"starting"}`）、シェルが終わったこと（`{"type":"exit","code":..}`）、失敗（`{"type":"error","message":".."}`）を送る。VM の起動に 1 分ほどかかることがあるので、そのあいだ画面が黙らないように `starting` を送る。
- **ほかのサイトからの接続を断る**：WebSocket の切り替えは GET で来るので、今の確認（GET 以外の要求だけ `Origin` を確かめる）では、ほかのサイトのページから利用者の cookie で端末を開かれてしまう（Cross-Site WebSocket Hijacking）。cookie で来た要求は、`Upgrade` のヘッダーがあれば GET でも `Origin` を確かめる。ブラウザは WebSocket の切り替えに必ず `Origin` を付けるので、画面からの接続は通る。
- **開いているあいだも確かめ直す**：SSE は 15 分で閉じてつなぎ直させ、そのときにセッションを確かめ直していた。端末は閉じると作業が消えるので、閉じずに、1 分ごとにセッション（またはトークン）と、利用者がまだログインできるかを確かめ、使えなくなっていれば理由を送って閉じる。`chloe web revoke` で消したセッションの端末は、1 分のうちに閉じる。
- **監査**：SSH のシェルと同じく、始まりと終わりを `session started` と `session ended` で残し、`via = "web"` とセッションの ID を付ける。入出力は残さない。
- **トークンでも開ける**：API のほかの経路と同じく、Bearer のトークンでも開ける。ブラウザでなければヘッダーを付けられるので、外のプログラムからも端末を使える。
- **画面**：端末は xterm.js（`@xterm/xterm`、`@xterm/addon-fit`）で描く。端末の画面のルート（`/terminal?workspace=<名前>`）を開いたときだけ読み込み、ほかの画面を重くしない。ワークスペースの名前に `/` が入るので、パスではなく検索パラメーターに置く。ワークスペースの一覧の各カードから開く。画面の幅と高さに合わせて端末の大きさを決め、変わったら知らせる（スマートフォンでキーボードが出たときも）。
- **スマートフォンのキー**：スマートフォンのキーボードには Esc、Tab、Ctrl、矢印がない。エージェントの CLI を操作するのに要るので、端末の下にこれらのキーの列を置く（Ctrl は次に打つ一文字に効く）。
- **入れないもの**：接続が切れたあとに同じシェルにつなぎ直すこと（SSH と同じく、切れればシェルは終わる。続けたい作業は VM の中の tmux などで守る）、ファイルの受け渡し、ポート転送の代わり、端末の中身の検索。

### 進め方

1. `chloe-gateway`：axum の `ws` を入れ、`/api/v1/workspace-terminal/{name}` で guest-agent とのあいだを中継する（`terminal.rs`）。`Upgrade` のある cookie の要求の `Origin` の確認、1 分ごとの確かめ直し、監査ログ。スペックに経路とフレームの型を足して書き出す。
2. `web/`：`features/terminal`（xterm.js、接続、キーの列）、`/terminal` のルート、ワークスペースのカードからのリンク。
3. 文書：`api.md`（経路とフレーム）、`usage.md`（Web の端末）、`install.md`（リバースプロキシで WebSocket を通す設定）、`web.md`、README。
4. 確かめる：フレームの読み書きと接続の状態は Vitest で偽の WebSocket を相手に確かめる。本物のゲートウェイを相手に、cookie で端末を開いてコマンドの出力が返ること、`Origin` のない切り替えが断られることを `mvp-test.sh` で確かめる（Node の `WebSocket` を使う小さなスクリプト）。ブラウザでの見た目は Playwright で手で確かめる。

### 結果（2026-10-23）

`mvp-test.sh` は 173 項目が通った。
新しく足した Web の画面の E2E（`web-test.sh`）は 16 項目が通った。
`chloe-gateway` の Rust のテストは 60 本、Vitest のテストは 20 本が通った。

- `mvp-test.sh` に 5 項目を足した。cookie で開いた端末で `TERM` が `xterm-256color`、利用者が SSH と同じ `user` になること、終了コードが返ること、`Origin` のない切り替え、ほかのサイトの `Origin`、メンバーでないワークスペースが断られることを確かめる（`images/guest/dev/web-terminal.mjs`）。Node の `WebSocket`（undici）はブラウザと違ってヘッダーを付けられるので、cookie と `Origin` を自分で渡す。
- **画面の E2E をリポジトリに入れた**：進め方では、ブラウザでの見た目を手で確かめるとしていた。手の確認は繰り返せないので、`web/e2e` に Playwright のテストを置き、`images/guest/dev/web-test.sh` がゲートウェイを起動して回すようにした（`test-all.sh web`）。スマートフォンの幅（明るい配色）と広い画面（暗い配色）で、一覧から端末を開く、コマンドの出力と端末の大きさ、Ctrl と ↑ のキーの列、終了コードと開き直し、開けないワークスペース、端末で待つ `chloe-ask` に Inbox で答える、を確かめる。コンソールに誤りが出たら落とすので、CSP の違反もここで分かる。結果はほかの確認と同じ `==RESULT==` の行で出す。
- **フレームを一つ足した**：決めたことの三つのほかに、シェルが起動したこと（`{"type":"started"}`）を送る。画面は、VM の起動を待っているあいだと、シェルが動いているあいだを分けて出す。
- **画面の幅**：枠はほかの画面を 760px に収めていたが、端末は幅いっぱいに描きたい。ルートが `staticData: { wide: true }` を申告し、枠がそれを見て幅を外す形にした。
- **端末のチャンク**：xterm.js は端末の画面のチャンク（356 kB、gzip で 91 kB）にだけ入り、Inbox とワークスペースの画面の読み込みは変わらない。
- **確かめていないこと**：iOS の Safari（visualViewport でキーボードの分だけ縮めること）は、Playwright の Chromium のスマートフォンの幅でしか確かめていない。TLS の待ち受けでの WebSocket は、`chloe_mtls::serve` が `with_upgrades()` を呼んでいることをコードで確かめただけである。1 分ごとの確かめ直しは、`chloe web revoke` で端末が閉じることを VM で確かめていない。

## 段階 23：VM の中の HTTP(S) のサーバーをブラウザで開く

エージェントは、VM の中で開発用のサーバー（Vite など）や、作ったアプリを動かすことが多い。
人がそれを見るには、今は SSH のポート転送（`ssh -L`）が要り、スマートフォンのブラウザからは見られない。
段階 20 と段階 22 では、VM へ向かう逆向きのプロキシとその認証が要るので、ポート転送の代わりを入れなかった。
この段階では、VM の中で公開したポートを HTTP(S) のサーバーとみなし、ゲートウェイがブラウザからの要求を中継する。

### 決めたこと（2026-10-23）

- **公開したポートだけを中継する**：VM の中で `chloe-ask port publish PORT [--https]` を実行したポートだけを中継する。公開していないポートの URL は、メンバーが開いても 404 にする。公開はデータベース（`published_ports`）に置き、取り消すまで残す。VM が止まっても残るので、URL を開くと VM を起動する。サーバーが動いていなければ 502 を返す。
- **VM の側の HTTP か HTTPS かは、公開するときに決める**：`--https` を付けると、ゲートウェイは VM の中のサーバーに TLS でつなぎ、証明書は確かめない（VM の中の開発用のサーバーは、自分で署名した証明書を使うことが多いからである）。既定は HTTP。ゲートウェイが最初のバイトから見分ける形は、実装が込み入り、見分けを誤ることがあるので採らない。
- **公開の経路**：`chloe-ask` は依頼と同じく `ask.chloe.internal` に送る（`POST /v1/ports`、`GET /v1/ports`、`DELETE /v1/ports/{port}`）。ランナーのプロキシは、問い合わせ用ソケットで `{"port": ...}` の問い合わせとしてコントロールプレーンへ届ける。どのワークスペースの公開かはソケットで決まるので、ほかのワークスペースのポートを公開することはできない。MCP のサーバーにも、ポートを公開して URL を返すツール（`publish_port`）を足す。エージェントがサーバーを起動したあと、人に URL を伝えられるようにするためである。
- **VM の外からは一覧と取り消しだけ**：管理 API（`GET /api/v1/workspace-ports/{name}`、`DELETE /api/v1/workspace-ports/{name}?port=`）、SSH の `chloe ws ports NAME` と `chloe ws unpublish NAME PORT`、Web の画面（ワークスペースのカードに、公開したポートのリンクを出す）でできる。公開は、そのポートで何が動いているかを知っている VM の中から行う。
- **プロキシは別のオリジンに置く**：VM の中のページはエージェントが書き換えられる。Web の画面と同じオリジンに置くと、そのページのスクリプトが利用者の cookie で依頼の承認などの管理 API を呼べてしまう。そこで、公開したポートごとに、ランダムな名前のホスト名 `<名前>.<プロキシのドメイン>` を割り当てる（`[api] proxy_url`、例えば `https://preview.example.com`）。ホスト名は公開ごとに違うので、ワークスペースどうしのページも互いのオリジンに入れない。ワイルドカードの DNS と証明書が要る。プロキシのドメインは、Web の画面とは登録できるドメインから分けることを勧める（同じサイトだと、VM の中のページが Web の画面の cookie を上書きしうる）。待ち受けは管理 API と同じで、`Host` でプロキシの要求を見分けて先に振り分ける。
- **ホスト名はランダムにする**：名前は英小文字と数字の 12 文字（base32、60 ビット）で、公開したときに作る。ワークスペースの ID とポートをホスト名に入れると、URL からワークスペースの数や使っているポートが分かり、試して当てられる。名前は公開し直して話し方を変えても保ち、取り消すと捨てる（取り消してから公開すると新しい名前になる）。プロキシのセッションとコードは名前に結び付け、取り消すと一緒に消す。
- **ログインは Web の画面に寄せる**：プロキシのホストの cookie がない要求は、Web の画面の `/api/auth/proxy` へ送る。そこで Web の画面のセッションを確かめ（なければログインの画面へ送り、終わったら戻す）、そのワークスペースに入れて、ポートが公開されていれば、一度だけ使えるコード（期限 1 分）を付けてプロキシのホストの `/__chloe/auth` へ戻す。プロキシのホストはコードをセッションに替え、cookie（`chloe_proxy`、ホストだけに付く、`HttpOnly`、`SameSite=Lax`）で渡す。プロキシのセッションは Web の画面のセッションに結び付け、ログアウトや `chloe web revoke` で一緒に消える。cookie はホストごとなので、あるポートのページが、ほかのポートのセッションを読むことはない。
- **トークンでも開ける**：`Authorization: Bearer <トークン>` を付ければ、cookie なしで開ける（curl などのため）。
- **ほかのサイトから送らせた要求を断る**：プロキシのホストはどれも同じドメインの下にあり、ブラウザから見ると互いに同じサイトなので、`SameSite=Lax` の cookie は、ほかのワークスペースの VM の中のページからの要求にも付く。WebSocket には CORS がないので、ほかのページから開いて中身を読めてしまう。cookie で来た要求は、`Sec-Fetch-Site` が `same-site` か `cross-site` なら、ページを開く GET（`Sec-Fetch-Mode: navigate`）のほかは断る。WebSocket の切り替えと GET と HEAD のほかの要求は、`Origin` があればそのホストのものに限る（`Sec-Fetch-*` を送らないブラウザのため）。トークンで来た要求は、ブラウザが勝手に付けるものではないので確かめない。
- **本物の値を VM に渡さない**：中継する前に、`Cookie` から `chloe_proxy` を、chloe のトークンで認証した要求からは `Authorization` を取り除く。VM の中のサーバーはエージェントが動かすので、渡すとトークンやセッションが VM に入ってしまう。アプリが自分で付けた cookie は、そのまま渡す。
- **要求のたびに確かめる**：管理 API と同じく、要求のたびに、セッションが生きているか、利用者がまだログインできるか、ワークスペースに入れるか、ポートが公開されているかを確かめる。
- **`Host` は `localhost:<ポート>` に書き換える**：Vite などは、知らない `Host` の要求を断る。元のホストは `X-Forwarded-Host` で渡す。アプリが `Host` から自分の URL を組み立てると `localhost` になることがある。
- **`X-Forwarded-Proto` は VM の中のサーバーとの話し方に合わせる**：`Host` と `Origin` と同じく、VM の中で開いたときに合わせる。公開の URL が `https` でも、`http` で話すサーバーには `http` を渡す（`--https` で公開したポートには `https`）。アプリが `X-Forwarded-Proto` を見て `https` へ送り直したり、`Secure` の cookie しか出さなくなったりするのを避けるためである。
- **利用者の IP アドレスを `X-Forwarded-For` で渡す**：ゲートウェイにつないできた相手の IP アドレスを、`X-Forwarded-For` の末尾に足す（nginx の `$proxy_add_x_forwarded_for` と同じ）。手前のリバースプロキシが付けた値は残す。先頭のほうは利用者が書けるので、アプリが信じてよいのは、信頼するプロキシの数だけ末尾から数えたものである。接続元のアドレスを読めるよう、HTTP の待ち受けは `into_make_service_with_connect_info` で、TLS の待ち受け（`chloe_mtls::serve`）は接続ごとに `ConnectInfo` を付けて動かす。
- **そのページ自身の `Origin` も `localhost:<ポート>` に書き換える**：Vite などは、HMR の WebSocket の `Origin` も確かめる。ブラウザが送る `Origin` がそのプロキシのホスト自身なら、VM の中で開いたときと同じ `http(s)://localhost:<ポート>`（`http` か `https` かは VM の中のサーバーとの話し方）にする。ほかのオリジンの `Origin` は、アプリが CORS や CSRF を正しく判断できるよう、書き換えずに渡す。ほかのサイトから送らせた要求を断る確認は、書き換える前の `Origin` で行う。
- **中継の作り**：要求ごとに、ポート転送と同じく guest-agent に `Connect` を送って VM の中のポートへの接続を作り、その上で hyper の HTTP/1.1 のクライアントで要求を送る（接続は使い回さない）。本文は溜めずに流す（SSE などのため）。WebSocket などの `Upgrade` は、両側の切り替えを待ってバイト列を中継する（Vite の HMR のため）。中継しているあいだは、ワークスペースを止めない（`controller.open` のセッションを持つ）。止まっていれば起動を待つ。
- **監査**：公開と取り消し、プロキシへのログイン（`proxy login`）、中継した要求（ログイン名、ワークスペース、ポート、メソッド、状態。パスは残さない）を残す。
- **VM から届かない**：VM からは、許可リストを通らなければプロキシのホストにも届かない。`*.chloe.internal` の名前にもプロキシを割り当てない。
- **入れないもの**：メンバーでない人への共有リンク、公開していないポートを開くこと、接続の使い回し、HTTP/2 での中継、VM の起動を待つあいだに出す画面（ブラウザは起動を待つ）。

### 進め方

1. `chloe-controller`：`published_ports` の表と、公開、一覧、取り消し。問い合わせ用ソケットの `{"port": ...}`。
2. `chloe-egress`：`ask.chloe.internal` の `/v1/ports`。
3. `chloe-ask`：`port publish|unpublish|list` と、MCP の `publish_port`。
4. `chloe-gateway`：`[api] proxy_url`、`Host` での振り分け、`/api/auth/proxy` と `/__chloe/auth`、プロキシのセッション（`proxy_sessions`）、中継（HTTP、HTTPS、`Upgrade`）。管理 API と `chloe ws ports` と `chloe ws unpublish`。スペックを書き出す。
5. `web/`：ワークスペースのカードの公開したポートのリンクと取り消し。
6. 文書：`configuration.md`（`proxy_url`）、`install.md`（ワイルドカードの DNS と証明書、リバースプロキシ）、`api.md`、`usage.md`、`web.md`、README。
7. 確かめる：ホスト名の読み書き、ヘッダーの取り除き、プロキシのセッションとコードは Rust のテストで確かめる。VM の中で公開したポートに、`Host` を付けた curl でトークンと cookie で届くこと、公開していないポートとメンバーでない人が断られること、`chloe_proxy` とトークンが VM に届かないこと、HTTPS のサーバーと WebSocket を中継できることを `mvp-test.sh` で確かめる。ブラウザでのログインの往復は `web/e2e` の Playwright で確かめる（Chromium は `*.localhost` をループバックに向けるので、DNS なしで確かめられる）。

### 結果（2026-10-23）

`mvp-test.sh` は 226 項目、Web の画面の E2E（`web-test.sh`）は 24 項目が通った。
Rust のテストは `chloe-controller` が 60 本、`chloe-gateway` が 69 本、Vitest のテストは 23 本が通った。

- `mvp-test.sh` に 53 項目を足した。VM の中で 127.0.0.1 だけで待ち受ける HTTP と HTTPS（自分で署名した証明書）のサーバー（`images/guest/dev/proxy-server.py`）を公開し、トークンで HTTP、HTTPS、POST（管理 API の本文の上限 2 MiB を超える 5 MB も）、WebSocket が届くこと、`Host` が `localhost:<ポート>` になること、アプリの cookie は届き、`chloe_proxy` とトークンは届かないことを確かめる。メンバーでない人、公開していないポート、取り消したポートが 404 になること、ブラウザでない要求が 401 になることも確かめる。ログインの往復は、cookie を付けた curl で一歩ずつたどる（コードを二度は使えない、ほかのポートのホストでは cookie が通らない、`next` に外のホストを渡しても同じホストに留まる、ログアウトするとプロキシのホストの cookie も通らない、ログインの前に開こうとしたポートへ戻る）。cookie で来た要求は、ほかのプロキシのホストの `Origin` からの POST と WebSocket、`Sec-Fetch-Site: same-site` の読み込みが 403 になり、自分の `Origin` からの POST と WebSocket、ほかのサイトのリンクから開くことは通ることを確かめる。VM の中の確認用のサーバーは、Vite と同じく `localhost` でない `Origin` の WebSocket を断るので、そのページ自身の `Origin` が `localhost:<ポート>` に書き換わることも、ブラウザの E2E を含めて確かめられる。ほかのオリジンの `Origin` は書き換わらないことも確かめる。`X-Forwarded-For` は、届いた値を残して末尾に接続元のアドレスが足されることを、`X-Forwarded-Proto` は、HTTP で公開したポートには `http`、HTTPS で公開したポートには `https` が届くことを確かめる。TLS の待ち受けで接続元のアドレスが読めることは、`chloe-mtls` のテストで確かめる。
- `web/e2e` に 3 本を足した。ページの中から自分のホストへ開く WebSocket が通り（ブラウザが `Sec-WebSocket-Accept` を照合するので、切り替えの応答のヘッダーが届くことも分かる）、ほかのポートのページから開くと、cookie が付いても断られることを確かめる。ゲートウェイのログでは、このとき `Sec-Fetch-Site` ではなく `Origin` の確認で断っていた（HTTP の `*.localhost` では、Chromium は `Sec-Fetch-Site` に「ほかのサイト」を示さなかった）ので、二つを重ねて確かめる形にしてよかった。残りの 2 本は、ワークスペースのカードのリンクから、新しいタブでポートが開くこと（`chloe_session` はプロキシのホストに付かない）と、ログインしていないブラウザで開くとログインの画面に送られ、ログインのあと元のパスに戻ることを確かめる。ホストの `*.localhost` は `::1` に向くことがあるので、Chromium には `--host-resolver-rules` で 127.0.0.1 に向けさせた。
- **ホスト名をランダムにした**：はじめは `<ポート>-ws-<ワークスペースの ID>` をホスト名にしていた。URL からワークスペースとポートが分かり、試して当てられるので、公開ごとのランダムな名前に替えた（[決めたこと](#決めたこと2026-10-23-3)）。名前が URL のホストにしか出ないので、Web の画面でコードを作る経路も `?workspace=&port=` から `?name=` に替えた。`mvp-test.sh` では、名前の形、公開し直しても名前が変わらないこと、取り消してから公開すると名前が変わり、前の URL と cookie が使えなくなることを確かめる。
- **削除の経路**：はじめは `DELETE /api/v1/workspace-ports/{port}/{name}` としていた。axum では、同じ位置に `{*name}` と `{port}` を並べられないので、`?port=` で渡す形にした。SSH のコマンドも、ほかの `chloe ws` と揃えて `chloe ws ports NAME`、`chloe ws unpublish NAME PORT` にした。
- **ログインのあとに戻す**：Web の画面のログインには戻り先を渡す仕組みがなかった。ログインしていないときは、開こうとしたポートを短い cookie（`chloe_proxy_return`、`/api/auth` だけ、10 分）に置いてログインの画面へ送る。GitHub のコールバックと、リンクでのログインのあとの画面は、`/api/auth/continue` を通る。cookie があればそのポートへ、なければ `/` へ送る。
- **要求のたびの所属の確認**：開発用のサーバーのページは、一回の読み込みで数百の要求を出す。要求のたびにログインできるかとワークスペースに入れるかを確かめるが、GitHub の所属は `chloe-github` が 5 分キャッシュするので、要求ごとに GitHub に問い合わせることはない。セッションとトークン、公開の有無はデータベースで毎回確かめるので、ログアウトと取り消しはすぐに効く。
- **メンバーでない人にも「公開していない」と返す**：ワークスペースがない、入れない、ポートを公開していないを区別して伝えると、ワークスペースの ID とポートを試して公開の有無を知られるので、どれも同じ 404 にした。
- **WebSocket の確かめ**：Node の `WebSocket` は名前を自分で引く。ホストの `*.localhost` が `::1` に向き、確かめるゲートウェイは 127.0.0.1 で待ち受けるので、`images/guest/dev/proxy-ws.mjs` は 127.0.0.1 につないで `Host` を付ける形で切り替えを書いた。
- **確かめていないこと**：本物のワイルドカードの DNS と証明書、手前のリバースプロキシ（nginx）を通した中継、本物の Vite の開発用のサーバーは確かめていない（`Origin` の確かめ方は、確認用のサーバーで Vite に似せただけである）。複数のホスト（`chloe-node`）に置いたランナーへの中継は、ポート転送と同じ `connect_agent` を通ることをコードで確かめただけである。

## 段階 24：画面からのワークスペースの操作と、端末から依頼に答える

Web の画面では、ワークスペースの状態を見て端末を開けるが、止める、VM の大きさや止めるまでの時間を変える、といった操作には SSH の `chloe ws` か TUI が要る。
大きさを変えたあと、すぐに効かせるために止めることもできない。
依頼に答えるにも、端末の画面を離れて Inbox へ移る必要があり、移ると端末の部品が消えてシェルが終わる。
エージェントに続きを頼みながら依頼に答える、という使い方では、端末を開いたまま操作できることが要る。
この段階では、画面からワークスペースを止めて設定を変えられるようにし、それらと依頼への答えを、端末を開いたまま重ねて使えるようにする。

### 決めたこと（2026-10-24）

- **API は変えない**：管理 API の `PATCH /api/v1/workspaces/{name}` で、止めること（`running: false`）、root、ディスク、VM の大きさ、止めるまでの時間をすでに変えられる。設定の今の値は `GET /api/v1/workspaces/{name}`（VM に尋ねない）で読む。依頼の出来事（`ask`）は依頼の一覧を読み直させるので、ワークスペースごとに絞った一覧もそのまま追従する。ゲートウェイを変えないので、VM を使う確認は回さない。
- **設定と依頼は、URL で開いて枠が重ねて描く**：設定は `_app` の検索パラメーター `?settings=<ワークスペース>&section=<セクション>` で開くモーダル、ワークスペースごとの依頼は `?asks=<ワークスペース>` で開く Drawer にする。開き閉じで変わるのは検索パラメーターだけでルートは変わらないので、端末の部品は作り直されず、シェルは動き続ける。ワークスペースの一覧からでも端末からでも、同じものを開ける。開く側は検索パラメーターを書き換えるリンクを置くだけなので、機能どうしが互いを使わずに済む。スマートフォンの幅では全画面にする。
- **重ねて描くものは機能が申告する**：機能は `overlays`（枠が描く部品）を申告する。依頼の Drawer は Inbox の機能が申告する。設定のモーダルの枠は、すべての機能のセクションを集めるので `app/` に置く。
- **設定はセクションを申告する形**：機能は `workspaceSettings` で、セクション（ID、名前、アイコン、並び順、描く部品）を申告し、`app/` が集めてモーダルに並べる。セクションは Machine、Ports、Policy の三つにする。Machine（VM の大きさ、root、ディスク、止めるまでの時間、止める操作）と Ports（公開したポートの一覧と取り消し）はワークスペースの機能が申告する。Policy（ワークスペースの規則）は、規則の型をスペックに出す段階で `features/policies` を作って足す。そのとき枠とほかの機能は書き換えない。
- **セクションは自分で読み、自分で保存する**：保存先の API はセクションごとに違う（Machine は `PATCH /workspaces/{name}`、Policy は `PUT /workspace-policies/{name}`）。まとめて保存せず、各セクションが自分の問い合わせ、保存のボタン、変更の有無を持つ。保存していない変更があるまま閉じようとすると、枠が確かめる。フォームの状態は `@mantine/form` で持つ（Mantine の仲間で、変更の有無と項目ごとの誤りを扱える）。
- **変えた項目だけを送る**：設定の値は、既定を当てはめたものしか返らず、既定か決めた値かは区別できない。この段階では今効いている値を出し、変えた項目だけを送る。止めるまでの時間だけは、既定に戻す（`default`）ことと止めない（`never`）ことを選べる。ディスクは大きくすることだけを受ける。
- **次の起動から効くもの**：VM の大きさ、root、ディスクは次の起動から効くので、そう書き添え、保存したときに VM が動いていれば「今すぐ起動し直す」を出す（CLI の案内と同じ）。起動し直すと開いている端末は閉じることも書く。
- **起動のボタンは置かない**：API は `running: true` を断る。起動は、端末や公開したポートを開いたときに起きる。止めたあとは、端末の画面の「New shell」で起動し直せる。
- **端末は止まったことを見分ける**：端末を開いたまま止めると、ゲートウェイは guest-agent との接続が切れたことを失敗として送る。モーダル、CLI、止めるまでの時間のどれで止まっても同じなので、端末は切れたときにワークスペースの状態を読み直し、止まっていれば「Failed」ではなく「Stopped」と出す。
- **端末のヘッダー**：メニューに、依頼（答えを待つ数のバッジ付き）、設定、起動し直す（止めてから新しいシェルを開く）を置く。答えを待つ依頼があれば、メニューの外にも数を出す。
- **新しい依頼の通知**：押すと `/inbox` へ移る代わりに、今の画面の上にそのワークスペースの依頼の Drawer を開く。端末を開いていても離れずに答えられる。
- **入れないもの**：ワークスペースの削除（元に戻せない。SSH と TUI で行う）、ワークスペースを作ること、規則の編集（Policy のセクションとして別の段階で足す）、既定か決めた値かを出すこと（API に項目が要る）。

### 進め方

1. `web/`：`@mantine/form` を入れる。`shared/feature.ts` に `overlays` と `workspaceSettings`、`_app` に検索パラメーター、枠に重ねて描く仕組みと設定のモーダルの枠を足す。
2. `features/workspaces`：Machine と Ports のセクション。カードに設定を開くリンク。
3. `features/inbox`：ワークスペースごとの依頼の Drawer と、通知から開くこと。
4. `features/terminal`：ヘッダーのメニュー、起動し直すこと、止まったことの見分け。
5. 文書：`web.md`（重ねて描くものと設定のセクションの申告）、`usage.md`。
6. 確かめる：フォームの値の変換と送る中身、変更の有無の確かめ、依頼の絞り込みは Vitest と MSW で確かめる。`web/e2e` では、端末を開いたまま設定と依頼を開き、`chloe-ask` に答えても端末が続くこと、設定から止めると端末が「Stopped」になり「New shell」で起動し直せることを、スマートフォンの幅と広い画面で確かめる。

### 結果（2026-10-24）

Vitest のテストは 35 本、Web の画面の E2E（`web-test.sh`）は 29 項目が通った。
`pnpm lint`、`pnpm format:check`、`pnpm typecheck`、`pnpm build` も通った。
ゲートウェイは変えていないので、`mvp-test.sh` などの VM を使うほかの確認は回していない。

- `web/e2e` に 3 本を足した。端末で `chloe-ask` を待たせたまま、ヘッダーのボタンから依頼の Drawer を開いて答え、閉じたあとも同じシェルで続けられること、端末のメニューから設定を開いて止めるまでの時間を保存し、タブの切り替えが URL に残り、閉じたあとも同じシェルであること、設定から止めると端末が「Workspace stopped」になり、「New shell」で起動し直せることを確かめる。
- **止めるテストは広い画面だけ**：止めると、`web-test.sh` が VM の中で動かした公開したポートのサーバーも止まり、あとに回る広い画面のポートのテストが落ちた。止めるテストは、最後に回る広い画面だけで確かめる。
- **止まった印**：止めたあとの端末の印は、決めたことの「Stopped」ではなく、シェルが終わった印と見分けやすいよう「Workspace stopped」にした。切れたときに止まったかを確かめる問い合わせは、止める操作が終わるまで動いていると返ることがあるので、切れてから 15 秒までは 2 秒ごとに読み直す。開けないワークスペースでは、この問い合わせが 404 になり、ブラウザがコンソールに出すので、その E2E で許した。
- **ディスクを小さくする値**：決めたことでは、ディスクを大きくすることだけを受けるとした。Mantine の数の欄は、下限より小さい値を、欄を離れたときに下限に戻すので、今の大きさより小さい値は送られない。
- **端末の起動し直し**：端末のメニューの Restart workspace は、確かめてから止め、終わったら新しいシェルを開く。
- **Playwright の `test.use`**：許すコンソールの誤りを二つの正規表現の配列で渡すと、Playwright は値と設定の組と読み、値が配列にならなかった。一つの正規表現にまとめた。
- **バンドル**：設定のモーダルとセクション（`@mantine/form` を含む）は枠が描くので、最初に読み込むチャンクに入る。端末のチャンクは変わらない。
- **確かめていないこと**：保存していない変更があるまま、ブラウザの戻るで閉じたときは確かめずに閉じる（TanStack Router の `useBlocker` は使っていない）。iOS の Safari で、モーダルの欄にキーボードが出たときに下の端末が縮み直すことは確かめていない。

## 段階 25：画面からワークスペースの規則を変える

段階 24 で、ワークスペースの設定をセクションで足せる形にしたが、規則（通信の許可と拒否）を変えるには、まだ SSH の `chloe ws policy set` か TUI が要る。
エージェントが遮断されたときに、どの層のどの規則で決まったかを見て、ワークスペースの規則を直す、という作業を、依頼に答えるのと同じく手元から行いたい。
管理 API には `/api/v1/workspace-policies/{name}` があるが、スペックでは規則の型を `Object` としか書いておらず、効いている規則の全体（ゲートウェイ、Organization、team の層）と、変えられるかどうかも返さない。
この段階では、規則の型を画面まで届け、設定のモーダルに Policy のセクションを足す。

### 決めたこと（2026-10-24）

- **型をスペックに出す**：`PathRuleConfig`、`Action`、`WorkspacePolicy` に `utoipa` の注釈を付け、`/api/v1/workspace-policies/{name}` の本文をその型にする。`chloe-policy` に `utoipa` の依存を足す。
- **効いている規則を返す経路**：`GET /api/v1/workspace-rules/{name}` で、TUI の Rules タブと同じもの（`ops::show_rules`）を返す。評価する順の規則とその出どころ（ゲートウェイ、持ち主の設定、ワークスペース、シークレットのために足したもの）、ワークスペース自身の規則、利用者が変えられるか、ワークスペースの規則の版である。ワークスペースに入れる人なら読める。
- **版で上書きを防ぐ**：通信の許可を承認すると、ワークスペースの規則に `ask-<ID>` の規則が足される。画面で編集しているあいだに承認されると、編集した規則の全体を `PUT` したときに、その規則が消える。そこで、ワークスペースの規則に版（保存した JSON の SHA-256 の先頭）を持たせ、`GET` は `ETag` と本文の `version` で返し、`PUT` に `If-Match` があれば、版が違うときに 412 で断る。`If-Match` のない `PUT`（`chloe ws policy set` と今の API の利用者）は、これまでどおり確かめずに置き換える。規則がないときの版は決まった値にする。
- **置き換えを不可分にする**：版の確かめと書き込みのあいだに別の書き込みが入らないよう、データベースでは、読んだ JSON と同じときだけ書き換える（`UPDATE ... WHERE config = ?`、ないときは `INSERT ... ON CONFLICT DO NOTHING`）。承認で規則を足す処理も、読んで足して書く形なので、同じ確かめを通し、ほかの書き込みと重なったら読み直して足し直す。
- **画面は構造のあるフォーム**：Policy のセクション（`features/policies`）は、規則ごとのカードに、宛先、メソッド、パス（タグの入力）、`action`（allow、deny、passthrough）、名前を置き、足す、消す、上下に動かすことができる。最初に一致した規則で決まるので、並び順を変えられることが要る。TOML の文字列の編集は入れない（スマートフォンで書きにくく、書き方の誤りもサーバーからしか分からない）。
- **上の層の規則も見せる**：ワークスペースの規則の上に、上の層の規則を読むだけで並べ、出どころの印を付ける。下の層は上の層を覆せないので、ワークスペースの規則を足しても効かない理由が分かるようにする。
- **確かめはサーバーに任せる**：`passthrough` の宛先の重なりなど、規則の確かめ（`WorkspacePolicy::check`）は画面で繰り返さず、保存したときのサーバーの誤りを出す。画面で確かめるのは、宛先が空でないことと、`passthrough` にメソッドとパスを書かないことだけにする。
- **変えられない人には読むだけ**：変えられない利用者（Organization の管理者でない人、個人の規則を許していないゲートウェイの利用者）には、規則を読むだけで出し、理由を書く。
- **版が違うとき**：412 を受けたら、編集した内容を残したまま、最新の規則を読み直すかを尋ねる。
- **入れないもの**：個人、Organization、team の設定（ワークスペースごとのモーダルの外に、別の画面が要る）、シークレット、規則の TOML の編集、規則を消す `DELETE`（空の規則の `PUT` で足りる）。

### 進め方

1. `chloe-policy`、`chloe-controller`：型の注釈。データベースの、版を確かめる読み書き。
2. `chloe-gateway`：`/api/v1/workspace-rules/{name}`、`ETag` と `If-Match`、412、承認で規則を足す処理の確かめと読み直し。スペックを書き出す。
3. `web/`：`features/policies` と Policy のセクション。
4. 文書：`api.md`（新しい経路、`ETag` と `If-Match`）、`usage.md`、`web.md`。
5. 確かめる：版の読み書きと、版が違うときに書かないことは、`chloe-controller` の Rust のテストで確かめる。`mvp-test.sh` で、効いている規則と出どころが返ること、`If-Match` が違うと 412 になり、ないと置き換えられること、変えられない人が断られることを確かめる。フォームの変換と並べ替え、412 のときの扱いは Vitest で、画面で規則を足すと VM の中から届くようになることは `web/e2e` で確かめる。

### 結果（2026-10-24）

`mvp-test.sh` は 241 項目のうち 240 項目が通った。
通らなかった 1 項目（`api-ws-policy-stale`）は、確かめる文字列の書き方の誤りで、ゲートウェイは 412 と正しい言葉を返していた。
文字列を直したあとは、`mvp-test.sh` を回し直していない。
Web の画面の E2E（`web-test.sh`）は 31 項目が通った。
Rust のテストは `chloe-controller` が 60 本、`chloe-gateway` が 69 本、Vitest のテストは 44 本が通った。

- `mvp-test.sh` に 17 項目を足した。効いている規則がゲートウェイと Organization の出どころを添えて返り、規則がないときの版が `none` であること、メンバーでない人には 404、個人の規則を許していないゲートウェイの利用者には `editable: false` と 403 が返ること、`passthrough` の規則が断られることを確かめる。`If-Match: "none"` で作れ、同じ版でもう一度送ると 412 になり、`ETag` の版が `/api/v1/workspace-rules` の `version` と同じで、その版で置き換えられ、古い版では 412、`If-Match` がなければ置き換えられることも確かめる。
- `web/e2e` に 1 本を足した。端末を開いたまま、Policy のセクションで `example.com` を許すと、VM の中からの `curl` が 403 から 200 になり、規則を消すと 403 に戻ることを確かめる。`web-test.sh` には GitHub App がないので、Organization のワークスペースの規則を変えられるよう、`admins` に利用者を足した。
- **画面での確かめ**：決めたことでは、`passthrough` にメソッドとパスを書かないことを画面で確かめるとしていた。ワークスペースの規則には `passthrough` を置けない（`PolicyLayer::check` が断る）ので、画面の `action` は allow と deny だけにした。
- **保存の途中に閉じる**：保存したという知らせは、フォームを新しい版に合わせる前に出ていた。そのあいだに閉じようとすると、保存していない変更を捨てるかを尋ね、保存が終わったあとも開いたままになった（E2E で分かった）。送った規則をすぐに保存したものとして扱い、閉じようとしていたなら、変更がなくなったところで閉じるようにした。
- **フォームの中のボタン**：Mantine の `ActionIcon` は `type` を書かないと送信のボタンになる。規則の欄で Enter を押すと、並べ替えのボタンが押された（Vitest で分かった）。`type="button"` を書いた。
- **E2E の時間**：テストが 3 分の時間切れで二度落ちると、`chloe web login` のコード（5 分）が切れ、あとのポートのテストもログインできずに落ちた。テストを直すと起きなくなった。
- **承認の読み直し**：承認で規則を足す処理が、ほかの書き込みと重なったときに読み直すことは、コードで確かめただけで、テストで重ならせてはいない。

## 段階 26：個人、Organization、team の設定の画面

段階 25 で、ワークスペースの規則は画面から変えられるようになった。
しかし、その上の層の個人、Organization、team の設定（規則、新しいワークスペースのルートの扱いの既定、GitHub のインストールトークンの範囲）を変えるには、まだ `chloe policy set` か TUI が要る。
Organization の管理者が、宛先を Organization 全体で許す、team のトークンの範囲を絞る、といった作業も、ワークスペースの規則と同じく画面から行いたい。
この段階では、ナビゲーションに Policies を足し、利用者が見られる設定の層を並べて、層ごとに見て変えられるようにする。

### 決めたこと（2026-10-24）

- **ナビゲーションは Inbox、Workspaces、Policies**：Policies（`/policies`）は `features/policies` が申告する。一覧から層を選ぶと、その層の画面（`/policies?scope=org:acme`）に移る。
- **層の書き方**：層はデータベースの持ち主と同じ書き方（`user:alice`、`org:acme`、`team:acme/dev`）にし、ゲートウェイの `[policy]` は `gateway` と書く。Organization と個人の名前は同じ形なので、`acme` だけでは区別できないからである。
- **層の一覧の経路**：`GET /api/v1/policy-scopes` で、TUI の Rules タブと同じ順（ゲートウェイ、個人、Organization、その team）に、層、変えられるか、その層自身の規則の数、その持ち主のワークスペースを返す（`ops::rule_scopes` を使う）。
- **層で効く規則の経路**：`GET /api/v1/policy-rules?scope=` で、その層で効く規則と出どころ、その層自身の設定（`PolicyLayer`）、版、変えられるかを返す。見られるのは、段階 25 までの `GET /api/v1/policies/{owner}` と同じく、その持ち主のメンバーか、設定を変えられる人である。個人の層は本人だけが見られる。ゲートウェイの層は誰でも見られ、変えられない。
- **型をスペックに出す**：`PolicyLayer`、`GitHubScope` に `utoipa` の注釈を付け、`/api/v1/policies/{owner}` と `/api/v1/policy` の本文をその型にする。
- **版で上書きを防ぐ**：段階 25 のワークスペースの規則と同じく、`GET /api/v1/policies/{owner}` と `GET /api/v1/policy` は `ETag` で版を返し、`PUT` の `If-Match` が違えば 412 で断る。データベースでは、読んだ JSON と同じときだけ書き換える。`If-Match` がなければ、これまでどおり確かめない。
- **変えられる項目**：規則、ルートの扱いの既定（`root`、書かなければ上の層か既定に従う）、トークンの範囲（`github` のリポジトリと、権限の名前と水準の組）。トークンの範囲は Organization と team だけに出す（個人の設定には書けない）。規則の欄は、段階 25 の Policy のセクションと同じ部品を使う。
- **ワークスペースへのリンク**：各層の下にその持ち主のワークスペースを並べ、押すとワークスペースの設定の Policy のタブ（`?settings=<名前>&section=policy`）を開く。ワークスペースの規則は、段階 25 のセクションで変える。
- **確かめはサーバーに任せる**：段階 25 と同じく、規則の確かめ（`PolicyLayer::check`）と、個人の設定に `github` を書けないことは、保存したときのサーバーの誤りを出す。
- **入れないもの**：ゲートウェイの `[policy]` を変えること（設定ファイルで書く）、設定を消す `DELETE` の画面（規則と項目を空にして保存すれば、上の層に従う）、シークレット。

### 進め方

1. `chloe-controller`：`PolicyLayer`、`GitHubScope` の注釈。持ち主の設定の、版を確かめる読み書き。
2. `chloe-gateway`：`/api/v1/policy-scopes`、`/api/v1/policy-rules`、持ち主の設定の `ETag` と `If-Match`。スペックを書き出す。
3. `web/`：規則の欄を部品に分け、`/policies` のルート、層の一覧と層の画面、ナビゲーションの申告。
4. 文書：`api.md`、`usage.md`、`web.md`。
5. 確かめる：版の読み書きは `chloe-controller` の Rust のテストで、層の一覧、層で効く規則、`If-Match` と 412、見られない人と変えられない人は `mvp-test.sh` で確かめる。フォームの変換（トークンの範囲を含む）と層の一覧は Vitest で、Policies から Organization の規則を足すと VM の中から届くようになることは `web/e2e` で確かめる。

### 結果（2026-10-24）

`mvp-test.sh` は 256 項目のうち 255 項目が通った。
通らなかった 1 項目（`api-policy-rules-not-member`）は、確かめる文字列の書き方の誤りで、ゲートウェイは 403 と正しい言葉を返していた。
文字列を直したあとは、`mvp-test.sh` を回し直していない。
Web の画面の E2E（`web-test.sh`）は 35 項目が通った。
Rust のテストは `chloe-controller` が 60 本、`chloe-gateway` が 69 本、Vitest のテストは 53 本が通った。

- `mvp-test.sh` に 16 項目を足した。層の一覧がゲートウェイから始まり、個人と Organization の層を、変えられるか、規則の数、ワークスペースを添えて返すこと、メンバーでない人の一覧に Organization が出ないことを確かめる。層で効く規則が出どころを添えて返り、層の設定と版が返ること、ゲートウェイの層は変えられず版が `none` であること、メンバーでない人とほかの人の個人の層は 403、書き方の違う層は 400 になることも確かめる。持ち主の設定の `ETag` が `/api/v1/policy-rules` の `version` と同じで、その版で置き換えられ、同じ版でもう一度送ると 412 になることを確かめる。
- `web/e2e` に 2 本を足した。端末を開いたまま、別のタブのナビゲーションから Policies を開き、`acme` の層で `example.com` を許すと、VM の中からの `curl` が 403 から 200 になり、規則を消すと 403 に戻ることを確かめる。Policies の層の下のワークスペースを押すと、その設定の Policy のタブが開くことも確かめる。
- **部品に分けた**：段階 25 の Policy のセクションから、規則の欄（`RuleList`）、上の層の規則（`InheritedRules`）、版を使った保存（`useVersionedSave`）、版が違うときの知らせ（`StaleAlert`）を分け、ワークスペースの規則と層の設定の両方で使う。
- **層の画面の上の層の規則**：上の層の規則には、シークレットの差し替えのために足した規則を出さない（その層で変えるものではなく、ワークスペースの規則の画面で見られる）。
- **確かめていないこと**：個人の規則を許したゲートウェイで、個人の層を画面から変えること（`web-test.sh` は個人の規則を許していない。個人の層の保存先が `/api/v1/policy` になることは Vitest で確かめた）。team の層とトークンの範囲を本物の GitHub App で確かめること。

## 段階 27：画面からワークスペースを作り、消す

画面では、ワークスペースの状態を見て、止めて、設定を変えられるが、作ることと消すことには、まだ SSH か TUI が要る。
ワークスペースは SSH のユーザー名（`alice+acme/dev/web`）で持ち主を書いて作るので、自分がどの Organization と team に入っているかを覚えていないと作れない。
この段階では、入れる持ち主（個人、Organization、team）を選ぶ欄からワークスペースを作り、設定のモーダルから消せるようにする。
持ち主の一覧は、段階 28 のシークレットの画面でも使う。

### 決めたこと（2026-11-02）

- **持ち主の一覧の経路**：`GET /api/v1/owners` で、利用者が入れる持ち主を、個人、Organization、その team の順に返す。欄は、持ち主（`user:alice`、`org:acme`、`team:acme/dev`。段階 26 の層と同じ書き方）、種類、名前、ワークスペースの名前の前に付ける部分（`""`、`acme/`、`acme/dev/`）である。`/api/v1/policy-scopes` は設定の層の一覧で、ゲートウェイの層とワークスペースを含み、`features/policies` のものなので、ワークスペースとシークレットの画面からは使わない。
- **team を GitHub から数える**：今の `owners_for` は、すでにワークスペースを持つ持ち主と `[memberships]` にある持ち主しか候補にしない。ワークスペースのない team は一覧に出ず、選べない。そこで `chloe-github` に、インストールトークンで Organization の team の一覧（`GET /orgs/{org}/teams`、ページ送り）を読む関数を足し、`owners_for` の候補に加える。所属は今の `team_role` で確かめ、team の一覧も所属と同じ時間だけ覚える。App の権限は今の Members（Read-only）で足りる。`owners_for` を使う設定の層の一覧と TUI にも、ワークスペースのない team が出るようになる。
- **作る画面**：Workspaces の一覧のツールバーに「New workspace」を置き、ページの中のモーダルで作る。欄は、持ち主の選択（Personal、Organization、team を Organization ごとにまとめる）、名前、ルートの扱い（Default、ephemeral、persistent。Default なら送らず、持ち主の設定の既定に従う）、閉じた「Advanced」の中に VM の大きさ、ディスク、止めるまでの時間を置く（空なら送らず、ゲートウェイの既定に従う）。選んだ持ち主と名前から、SSH で使う名前（`acme/dev/web`）を欄の下に出す。端末の上で開く必要はないので、重ねて開くもの（`?settings=`）にはしない。
- **名前を組むのは画面**：API は変えない。`POST /api/v1/workspaces` の `name` に、前に付ける部分と名前をつないで送り、`WorkspaceRef::parse` が確かめる。画面で確かめるのは、名前が空でないことと、使える文字（英数字、`-`、`_`、64 文字まで、`-` で始まらない）だけにする。
- **作ったあと**：一覧を読み直し、作ったワークスペースのカードへ移る。作っただけでは VM は起動しない（端末を開くと起動する）ことを、知らせに書く。
- **消すのは設定のセクション**：`features/workspaces` が、設定のモーダルの最後に Danger のセクションを申告する。消すボタンを押すと、ワークスペースの名前を打ち込ませて確かめる。「ディスクも消す」（`disks=true`）を選べ、選ばなければディスクがランナーのホストに残ることを書く。動いていれば止めてから消す（`Controller::remove` が止める）ので、開いている端末が閉じることも書く。
- **消したあと**：モーダルを閉じ、一覧を読み直す。消したワークスペースの端末の画面にいれば、`/workspaces` へ移る。
- **消せる人**：API と同じく、そのワークスペースに入れる人である（SSH の `chloe ws rm` と同じ）。画面だけの制限は足さない。
- **入れないもの**：名前や持ち主を変えること（API にない）、作るときに規則を書くこと（作ったあとに Policy のセクションで書く）。

### 進め方

1. `chloe-github`：Organization の team の一覧と、それを覚えておくこと。
2. `chloe-gateway`：`owners_for` の候補に team を足す。`/api/v1/owners`。スペックを書き出す。
3. `web/`：持ち主の書き方（段階 26 の `features/policies/layer.ts` の一部）と、持ち主の問い合わせと選択の部品を `shared/` に移す。`features/workspaces` に作るモーダルと Danger のセクション。
4. 文書：`api.md`（`/api/v1/owners`）、`usage.md`、`web.md`。
5. 確かめる：team の一覧のページ送りと覚えておくことは、偽の GitHub を相手に `chloe-github` の Rust のテストで確かめる。`mvp-test.sh` で、持ち主の一覧が個人、Organization、team の順に返り、メンバーでない Organization が出ないことを確かめる。名前の組み立て、送る中身（Default と空の欄を送らないこと）、持ち主の選択は Vitest で確かめる。`web/e2e` で、team を選んで作るとカードが出て、端末を開けること、設定から名前を打ち込んで消すと一覧から消えることを、スマートフォンの幅と広い画面で確かめる。`web-test.sh` には GitHub App がないので、team は `[memberships]` で与える。

### 結果（2026-11-02）

`mvp-test.sh` は 268 項目、Web の画面の E2E（`web-test.sh`）は 39 項目がすべて通った（段階 28 と合わせて回した）。
Rust のテストは `chloe-github` が 8 本、`chloe-gateway` が 70 本、`chloe-controller` が 60 本、Vitest のテストは 68 本が通った（段階 28 を含む）。

- `chloe-github` のテストに、team の一覧をページを送って読み、覚えておき、インストールしていない Organization では空になることを足した。
- `mvp-test.sh` に、入れる持ち主の一覧（`[memberships]` で与えたワークスペースのない team を含む）と、メンバーでない人の一覧を確かめる 2 項目を足した。
- `web/e2e` に 1 本を足した。team を選んでワークスペースを作り（VM は 1 vCPU、2 GiB）、カードから端末を開き、端末のメニューの設定の Delete で、名前を打ち込んでディスクごと消すと、一覧へ移ってカードが消えることを確かめる。
- **E2E で分かった誤り**：消したあとに一覧へ移るときに、閉じるための関数（`closeOverlays`）で検索パラメーターを作っていたので、端末の `workspace=` が一覧の URL に残った。検索パラメーターを空にして移るようにした。
- **持ち主の書き方を `shared/` に移さなかった**：決めたことでは、段階 26 の層の書き方を `shared/` に移すとした。`/api/v1/owners` が種類、表示の名前、名前の前に付ける部分を返すので、画面で持ち主の書き方を読む必要がなくなり、`features/policies` はそのままにした。`shared/` に置いたのは、問い合わせ（`shared/owners.ts`）と選ぶ欄（`shared/ui/OwnerSelect`）である。
- **作ったあとのカード**：作ったワークスペースのカードは、枠の色を変え、そこまで動かす。
- **一度だけ落ちた確認**：最初の回で、`mvp-test.sh` の control plane down の 2 項目が、ゲートウェイを止めたあとに VM の vsock につながらず落ちた。web の確認と並べて回していた。この段階で触っていない部分で、二回目は通った。
- **確かめていないこと**：本物の GitHub App で、ワークスペースのない team が一覧に出ること（`web-test.sh` と `mvp-test.sh` は team を `[memberships]` で与える）。team の多い Organization で、一覧を作るときの GitHub への問い合わせの数（team ごとに所属を確かめ、結果は 5 分覚える）。

## 段階 28：画面からシークレットを登録する

シークレットの登録には、SSH の `chloe secret set` か TUI が要る。
段階 20 では画面でシークレットを扱わなかったので、cookie のセッションからの登録（`PUT /api/v1/secrets/{name}`）を断った。
API キーを替える、team に AWS の鍵を置く、といった作業も、ワークスペースや規則と同じく画面から行いたい。
この段階では、cookie での登録を許し、持ち主ごとのシークレットの一覧と、定義のすべてを編集できるフォームを足す。

### 決めたこと（2026-11-02）

- **cookie での登録を許す**：`set_secret` の `refuse_session` を外す。API トークンの作成は、これまでどおり断る。
- **安全の境目**：段階 20 で守りたかったのは、画面に XSS があったときに、期限のあるセッションから、期限のない認証情報を持ち出されないことである。シークレットは値を読み出せない。API の `PUT` は、定義を変えるときも必ずすべての欄の値を求め、今の値を残して定義だけを変えること（`keep_secret_values`）は TUI にしかない。そのため、XSS があっても、攻撃者の知っている値に置き換えることはできるが、登録してある本物の値を別の宛先へ向け直すことはできない。API と画面で `keep_secret_values` を使わないことを決まりとし、`web.md` の安全の節を、この境目に書き直す。値のない定義の `PUT` が 400 になることを `mvp-test.sh` で確かめて、決まりを固める。
- **型をスペックに出す**：`SecretInput`、`FieldInput`、`SecretSpec`、`FieldSpec`、`InjectSpec`、`InjectFormat`、`SignSpec`、`SignKind`、`FileSpec`、`FileOwner` に `utoipa` の注釈を付け、`PUT` の本文と `SecretView` の `spec` をその型にする（今は `Object`）。
- **持ち主の一覧に権限を足す**：段階 27 の `/api/v1/owners` に、シークレットを変えられるか（`can_manage_secrets`）を足す。変えられない人には、一覧と定義を読むだけで出す。
- **一覧に定義を添える**：一覧のカードに、名前、組み込みか、環境変数、差し替えと署名の宛先を出したい。名前ごとに `GET /api/v1/secrets/{name}` を呼ばずに済むよう、`GET /api/v1/secrets` に `entries`（名前、組み込みか、定義）を足す。`names` は残す。
- **雛形は一か所から**：TUI の雛形（`deploy/secrets/*.toml` を埋め込んだ `secret_form::TEMPLATES`）を `tui` の外に移し、`GET /api/v1/secret-templates` で、値を除いた定義として返す。画面に TOML を持たせて二か所で合わせることはしない。
- **画面**：ナビゲーションに Secrets（`/secrets?owner=org:acme`）を足し、`features/secrets` が申告する。上に持ち主の選択（段階 27 の部品）を置く。team を選んだときは、Organization のシークレットのうち team にない名前も、「from acme」の印を付けて読むだけで並べる（team のワークスペースでは、同じ名前なら team のものが優先し、なければ Organization のものを使うため）。これは画面が Organization の一覧も読んで組み、API は変えない。
- **値だけを替える**：登録してあるシークレットと組み込みの種類（`github_token`）は、カードの「Update value」で、欄ごとの値だけを送る（定義を送らなければ、登録してある定義を使う）。
- **定義の構造のあるフォーム**：新しいシークレット（空からか雛形から）と「Edit definition」は、同じフォームで編集する。名前、欄（一つの値か、いくつかの欄か。欄ごとに名前、環境変数（タグの入力）、プレースホルダー、値）、差し替えの規則（欄、宛先、ヘッダー、形式、`basic-password` ならユーザー名の欄）、署名の規則（方式、宛先。方式が求める欄の名前を添える）、置くファイル（パス、中身、持ち主、パーミッション。中身に `{欄の名前}` を書けることを添える）を、足す、消すことができる。差し替えの規則の欄と、署名とファイルが使う欄は、定義した欄から選ばせる。TOML や JSON の文字列の編集は入れない（段階 25 と同じ理由）。
- **定義を変えるときは値を入れ直す**：上の安全の境目のため、「Edit definition」では、すべての欄の値を空で出し、入れなければ送れない。そう書き添える。
- **値を残さない**：値の欄は `PasswordInput` にし、自動の入力を切る。送ったら、成功しても失敗しても値の欄を空にする。TanStack Query の `useMutation` は送った中身を状態に持ち続けるので、登録の mutation は `gcTime: 0` にして、終わったら捨てる。値を `console` やエラーの知らせに出さない。
- **確かめはサーバーに任せる**：定義の確かめ（`SecretSpec::validate`。署名の方式が求める欄、ファイルのパスと中身の参照など）は、保存したときのサーバーの誤りを出す。画面で確かめるのは、空であってはならない欄だけにする。
- **効くとき**：登録すると、動いているワークスペースに新しい方針を送る（`refresh_running_under`）。新しい種類のプレースホルダーは、このあとに開くシェルから入り、開いているシェルの環境は変わらないことを、保存の知らせに書く。
- **版は持たせない**：シークレットには版がなく、二人が同時に定義を変えると後の保存が勝つ。保存するたびにすべての値を入れ直すので、気付かずに他人の値を消すことは、規則ほど起きない。CLI と TUI と同じく、この段階では入れない。
- **入れないもの**：値を読むこと（API にない）、GitHub のユーザートークン（`chloe github login` が扱う）、シークレットの名前を変えること。

### 進め方

1. `chloe-controller`：シークレットの型の注釈。雛形を `tui` の外に移す。
2. `chloe-gateway`：`refuse_session` を外す。`/api/v1/secrets` の `entries`、`/api/v1/secret-templates`、`/api/v1/owners` の `can_manage_secrets`。スペックを書き出す。
3. `web/`：`features/secrets`（一覧、値だけを替えるフォーム、定義のフォーム、消す確かめ）と、ナビゲーションの申告。
4. 文書：`api.md`（cookie で断る操作からシークレットを外す、新しい経路と欄）、`usage.md`、`web.md`（安全の節）。
5. 確かめる：雛形が `SecretInput` として読めて、値を入れれば登録できることは、`chloe-gateway` の Rust のテストで確かめる。`mvp-test.sh` で、cookie での登録が通り、`Origin` のない登録とメンバーで管理者でない人の登録が断られること、値のない定義の `PUT` が 400 になること、`entries` と雛形が返ることを確かめる。フォームの値と送る中身の変換（一つの値、いくつかの欄、差し替え、署名、ファイル、値だけ）、値の欄が送ったあとに空になること、team の画面で Organization のシークレットを並べることは Vitest で確かめる。`web/e2e` で、画面から httpbin.org のヘッダーに差し替えるシークレットを登録すると、開いている端末で新しいシェルの環境変数にプレースホルダーが入り、`curl` で送ると本物の値に差し替わること、消すと差し替わらなくなることを確かめる。

### 結果（2026-11-02）

段階 27 と合わせて回した `mvp-test.sh`（268 項目）と `web-test.sh`（39 項目）がすべて通った。

- `chloe-gateway` の Rust のテストに、すべての雛形が定義として読めることを足した。
- `mvp-test.sh` に 10 項目を足した。cookie で定義と値を登録でき、`entries` に定義が返ること、値のない定義の `PUT` が 400 になり、差し替えの宛先が変わらないこと、`Origin` のない登録とメンバーで管理者でない人の登録が断られること、登録したシークレットが VM の中の `curl` で本物に差し替わること、消せること、雛形が返ること、値がゲートウェイのログに残らないことを確かめる。`/api/v1/owners` の確認は、`can_manage_secrets` を含む形に直した。
- `web/e2e` に 1 本を足した。端末とは別のタブの Secrets で acme を選び、空から httpbin.org のヘッダーに差し替えるシークレットを登録し、新しく開いた端末で環境変数にプレースホルダーが入り、`curl` で送ると本物の値に差し替わること、消すと宛先が許されなくなり 403 になることを確かめる（シークレットの差し替えの宛先は、シークレットのために足す規則で許される）。
- **Vitest で分かった誤り**：送った中身を捨てるための `reset` を、mutation の全体の `onSettled` で呼んでいた。TanStack Query は、捨てたあとの呼び出しごとの処理（値の欄を空にする、モーダルを閉じる）を呼ばないので、どちらも起きなかった。呼び出しごとの `onSettled` の最後で捨てるようにした。
- **値だけを替えるときの本文**：欄が一つのものと組み込みの種類は値だけを送る。欄がいくつもあるものは、API が欄ごとの値を定義と一緒にしか受けないので、今の定義に値を添えて送る。
- **組み込みの種類**：New secret から、組み込みの `github_token` を値だけで登録できるようにした。
- **確かめていないこと**：team の maintainer がシークレットを変えること（GitHub App が要る）。スマートフォンの幅での定義のフォームの見た目は、E2E が通ることだけを確かめ、スクリーンショットで確かめていない。

## 段階 29：チャットの AI からワークスペースのシェルを操作する MCP

claude.ai などのチャットの AI からワークスペースのシェルを操作したい。
今の `chloe-ask mcp` は、VM の中のエージェントが人に依頼を出すための標準入出力のサーバーで、向きが逆である。
この段階では、ゲートウェイにリモートの MCP のサーバー（Streamable HTTP）を置き、OAuth で許可したワークスペースのシェルを、使い捨ての実行と、接続が切れても残る端末（永続 PTY）で操作できるようにする。
VM の中のエージェント（Claude Code、Codex）をチャットから動かすことは、この段階では入れない。

参考にしたもの（2026-12-06 に調べた）：herdr のソケット API（ペインの `pane.read`、`pane.send_text`、`pane.send_keys`、`pane.wait_for_output`、エージェントの `agent.prompt`、`agent.wait`）、herdr の MCP のラッパー（aelaguiz/herdr-mcp は認証なしの標準入出力、Pakheria/herdr-mcp は OAuth 2.1 と MCP Tasks）、Strands Shell の `shell`（一回の実行と既定 30 秒の時間切れ）、Desktop Commander の `start_process` と `read_process_output`（時間内に終わらなければ途中の出力を返し、続きを読ませる）、tmux-mcp と iterm-mcp（端末に打ち込んで読み返す）。
どれも、対話のプログラムで止まること、ANSI のエスケープ、出力の多さ、終わらないコマンドを課題にしている。

### 決めたこと（2026-12-06）

- **置き場所**：ゲートウェイの管理 API と同じ待ち受けに `/mcp` を置く。rmcp の `StreamableHttpService` を axum に載せる（`transport-streamable-http-server` の機能を足す）。`public_url` が要る。
- **認証は OAuth だけ**：API トークン（`chloe_...`）は受けない。ゲートウェイが認可サーバーになり、protected resource と authorization server のメタデータ、動的なクライアントの登録（DCR）、PKCE（S256）の認可コード、リフレッシュトークン（使うたびに替える）を持つ。ログインは Web の画面の GitHub のログインを使う。トークンとコードはハッシュだけを保存する。
- **認可サーバーは oauth-as を使う**（2026-12-06 に決めた）：rmcp の auth 機能はクライアント用だけである。oxide-auth は 2024-06 から更新がなく、DCR を持たない。oauth-as（1.2.0）は、認可コードと PKCE S256、DCR（RFC 7591、方針を入れたときだけ有効）、リフレッシュトークンのローテーションと使い回しの検出、RFC 9728 のメタデータを持ち、保存は `Storage` トレイトをホストが実装する。chloe は `Storage` を SQLite で実装し、crate の適合テスト（`test-util`）で確かめる。同意したときに渡す `subject` には chloe の許可の ID を入れ、許可が利用者とワークスペースを持つ。
- **許可ごとに一つのワークスペース**：同意の画面で、クライアントの名前、戻り先のホスト（DCR は誰でも登録できるので目立たせる）、利用者が入れるワークスペースの一覧を出し、一つを選ばせる。発行するトークンは、利用者、ワークスペース、クライアントの組（許可）に結び付ける。ツールはワークスペースを引数に持たず、AI が別のワークスペースを指すことはできない。別のワークスペースを使うには、もう一度許可する。
- **許せる人**：そのワークスペースに入れる人なら誰でもよい（共有のワークスペースではメンバー全員）。Organization の設定で MCP を禁じることは、この段階では入れない。呼び出しのたびに、今のトークンと同じく、利用者がまだそのワークスペースに入れるかを確かめ直す。
- **許可の一覧と取り消し**：Web の画面と `chloe mcp list` / `chloe mcp revoke ID` で、許可（クライアント、ワークスペース、作った日、最後に使った日）を見て取り消せる。取り消すと、その許可のアクセストークンとリフレッシュトークンが効かなくなる。永続 PTY は消さない（ワークスペースのもので、許可のものではない）。
- **永続 PTY は guest-agent が持つ**：tmux に任せず、guest-agent が PTY を開いて持ち続ける。接続が切れても、ゲートウェイが再起動しても残り、VM が止まると消える。guest-agent の中で端末のエミュレーターを通し、ANSI を除いた画面とスクロールバック（行の上限あり）を返す。プロトコルの版を上げ、セッションを開く、一覧、書く、キー、読む、待つ、閉じるの要求を足す。将来、Web の端末と SSH からつなぎ直すときにも同じ仕組みを使う。
- **コマンドの終わりを知る**：PTY の前面のプロセスグループ（`tcgetpgrp`）がシェル自身なら `idle`、違えば `running`（前面のコマンドの名前を添える）とする。画面を読んで推し量らない。イメージの `/etc/profile.d` で OSC 133 の印を出させ、コマンドの終了コードも取る。
- **使い捨ての実行もジョブにする**：`exec` は端末なしで、標準入力を閉じて動かす。guest-agent がジョブとして持つので、MCP の接続やゲートウェイの再起動で切れず、結果を拾い直せる。終わったジョブの結果は、一定の数と時間だけ残す。
- **ツール**：
  - `status`：VM の状態、セッションの一覧と各状態、作業中か。
  - `exec(command, cwd?, timeout_ms?)`：終了コード、標準出力と標準エラー出力の末尾、切り詰めたか、かかった時間。
  - `session_open(name?, cwd?)`、`session_list`、`session_close(session)`。
  - `session_send(session, text, enter=true)`：文字を打ち込む。
  - `session_keys(session, keys)`：`ctrl+c`、`esc`、`up`、`enter` などの名前のキー。
  - `session_read(session, source=screen|scrollback, lines?, after?)`：`after` は前の読み出しが返した位置で、続きだけを返す。
  - `session_wait(session, until=idle|pattern, pattern?, timeout_ms)`：プロンプトに戻るか、パターンが出るまで待ち、そこまでの出力の末尾を返す。
- **長い処理は MCP Tasks**：`exec` と `session_wait` は、クライアントが Tasks（`io.modelcontextprotocol/tasks`）を申告していれば Task として返す。rmcp の `TaskManager` を使う。VM が止まっていれば起動する（約 1 分）ので、止まっているときの最初の呼び出しも Task にする。Tasks を申告しないクライアントには、決めた時間だけ待って、まだ動いていることとジョブやセッションを返し、続きは `session_wait` と `session_read` で追わせる。`TaskManager` は状態をメモリに持つので、ゲートウェイが再起動すると Task は消えるが、ジョブとセッションは VM に残る。
- **出力の量**：既定で末尾を返し、行数とバイト数の上限で切って、切ったことを書く。出力は VM から来た信用できない文であることを、結果の中で区切って示す（チャットの AI がほかのコネクタも持つため）。
- **作業中**：ジョブが動いているあいだと、セッションの前面でコマンドが動いているあいだは、guest-agent が `/run/chloe/activity` に `mcp-<id>` の印を置き、今の仕組みで VM を止めない。プロンプトで待っているだけのセッションは作業中にしない（開いたままのセッションで VM が止まらなくなるのを防ぐ）。セッションごとの `idle` / `running` は `status` と `session_list` で返す。
- **記録は入力だけ**：ツールを呼ぶたびに、監査の記録（`target: "audit"`）に、利用者、許可の ID、クライアントの名前、ワークスペース、ツール、入力（`exec` のコマンド、`session_send` の文、`session_keys` のキー。長さの上限で切る）、終了コード、かかった時間を残す。出力の中身は残さない。
- **秘密の境目**：VM に入るものは今と変わらない。OAuth のトークンとコードは VM に入らない。
- **入れないもの**：VM の中のエージェントを動かすこと、ファイルの読み書きのツール（シェルで足りる）、公開したポートと依頼のツール、Organization による禁止、許可の範囲を読むだけに絞ること。

### 進め方

1. `chloe-agent-proto` と `chloe-guest-agent`：永続 PTY とジョブの要求、端末のエミュレーター、前面のプロセスグループによる状態、作業中の印。イメージに OSC 133 の設定。
2. `chloe-runner`、`chloe-controller`：新しい要求をゲートウェイから VM まで通す。
3. `chloe-gateway`：OAuth の認可サーバー（メタデータ、DCR、同意の画面、トークン）と、許可の保存（新しいマイグレーション）。
4. `chloe-gateway`：`/mcp` のツール、Tasks、監査の記録。`chloe mcp list/revoke` と管理 API。
5. `web/`：同意の画面（ワークスペースの選択）と許可の一覧。
6. 文書：`usage.md`（チャットの AI からつなぐ）、`api.md`、`configuration.md`、README。
7. 確かめる：PTY の状態の判定、出力の切り詰め、`after` の続き読み、OAuth の流れ（PKCE の誤り、別のワークスペースへのトークンの使い回し、取り消し）は Rust のテストで確かめる。VM のテストでは、OAuth で許可してセッションを開き、`sleep` の間は `running` と作業中の印になり、終わると `idle` に戻ることを一つ確かめる。

対象のクライアントは Tasks と DCR に対応していそうだ、と利用者は見ている（2026-12-06。chloe の側では、本物のクライアントからの接続をまだ確かめていない）。

### 途中の結果（2026-12-06）

- **guest-agent の永続 PTY とジョブ**：`ClientMessage::Shell` と `AgentMessage::Shell` を足した。一回の接続で要求を一つ送り、答えを一つ受けて閉じる。待っているあいだにホストが閉じると、待つのをやめるが、セッションとジョブは止めない。
- **プロトコルの版は上げなかった**：決めたことでは版を上げるとしたが、postcard は enum の末尾に足した variant なら、今までのメッセージの符号を変えない（テストで固めた）。版を上げると、古いイメージに新しいゲートウェイから `Exec` を送れなくなる。古い guest-agent は `Shell` を読めずに接続を閉じるので、ゲートウェイはそれを「イメージが古い」という誤りにする。
- **画面と記録**：vt100 crate の端末エミュレーターに、スクロールバックを持たせずに通し、画面から押し出された行を受け取って記録にする（1 万行まで）。折り返した行は一行につなぐ。代替画面（エディターなど）の行は記録しない。一回の読み出しは 2,000 行、512 KiB、一行 16 KiB までにする。
- **状態**：前面のプロセスグループがシェル自身なら `idle` とする。VM の中では PTY の上にいるのが runuser で、シェルはその子なので、runuser の子も `idle` とみなす。`idle` を待つときは、出力と入力が 300 ms 止まっていることも求める（打ち込んだ直後に、コマンドが始まる前のプロンプトを見ないため）。
- **閉じる**：runuser は SIGHUP を受けても子に渡さないので、端末のセッションに属するすべてのプロセスに SIGHUP を送り、5 秒後に残っていれば SIGKILL を送る。
- **ジョブ**：自分のプロセスグループで動かす。時間切れでは SIGTERM、5 秒後に SIGKILL を送る。bash が終わったあとは、バックグラウンドに残ったプロセスが出力のパイプを持っていても、0.5 秒で読むのをやめて終わったことにする。一覧（`List`）には出力の中身を入れず、大きさだけを返す（答えのフレームの上限 1 MiB に収めるため）。
- **終了コード**：`/etc/profile.d/zz-chloe-shell-session.sh` が、セッションのシェル（`CHLOE_SHELL_SESSION=1`）でだけ、プロンプトの前に OSC 133 の `D;<終了コード>` を出す。

### 結果（2026-12-06）

`images/guest/dev/test-all.sh mcp`（新しい `mcp-test.sh`、38 項目）と `web`（41 項目）がすべて通った。smoke（27 項目）と mvp（268 項目）も通った。
Rust のテストは `chloe-guest-agent` が 24 本、`chloe-controller` が 66 本、`chloe-gateway` が 77 本、Vitest は 72 本が通った。
web を smoke、mvp と並べて回すと、ほかの確認が Docker のネットワークを作ったときに Chromium が `ERR_NETWORK_CHANGED` で読み込みを落とすことがあった。web は単独で回す。

- **認可サーバーの保存**：oauth-as の `MemoryStorage` を中身にして包む `OAuthStore`（`chloe-controller` の `mcp.rs`）を書いた。トークンは SHA-256 に置き換えてから中身と SQLite に渡し、読むときに差し出されたトークンを記録に戻す。変える操作は一つずつ順に行い、終わったら SQLite に書き写す。起動したときにクライアントと期限内のトークンを読み戻す。認可コード、デバイスの許可、取り消しの記録（barrier）はメモリにだけ置く（数分で切れ、再起動をまたいで進む発行はない）。crate の適合テスト（`check_storage`）が通る。
- **認可の入口は chloe が持つ**：oauth-as の HTTP サービスの `/authorize` は、同意の前に subject を決める作りなので、ワークスペースを選んでから許可を作る流れに合わない。`/oauth/authorize` は chloe が受け、`validate_authorization_request` と `issue_authorization_code(UserApproval::granted(.., "mcp-grant:<ID>"))` を呼ぶ。登録、トークン、取り消し、メタデータは crate のサービスに任せる。
- **同意の画面は Web の画面（React）に置く**（利用者が決めた、2026-12-06）：一度はゲートウェイが出す HTML にしたが、Web の画面に移した。`/oauth/authorize` は要求を確かめ、ログインしていれば同じ要求を付けて `/connect` へ送る。ログインしていなければ、要求を cookie（`chloe_mcp_return`）に覚えて `/login` へ送り、ログインのあと `/api/auth/continue` から戻す。画面は `GET /api/v1/mcp-consent?request=` で中身を読み、`POST /api/v1/mcp-consent` で答えて、返ってきた `redirect` へ移る。この二つは Web の画面のセッションだけが使え、API トークンは断る。cookie での POST は今の API と同じく `Origin` で確かめるので、CSRF のトークンは持たない。
- **MCP サーバーは設定で有効にする**（利用者が決めた、2026-12-06）：`[api] mcp = true` のときだけ、`/mcp` と OAuth の経路を出す。既定はオフである。`public_url` が要る。誰でも登録できる DCR を、更新しただけで公開しないためである。
- **DCR の方針**：戻り先がすべて `https`、またはループバックの `http` のクライアントだけを登録する。
- **ツールの名前**：`session_list` は `status` に含めた。`exec` が待ちきれなかったジョブを追うため、`exec_status` と `exec_kill` を足した。
- **rmcp の Host の検査**：`StreamableHttpService` は既定でループバックの `Host` しか受けないので、`public_url` のホストを `allowed_hosts` に入れる。
- **許可の一覧と取り消し**：`/api/v1/mcp-grants`、`chloe mcp list/revoke`、Web の画面の Connections。取り消すと許可を消し、その subject のトークンの family を取り消す。許可がなければトークンは断るので、取り消しはすぐ効く。
- **見直しで直したこと**：
  - 許可の ID を `AUTOINCREMENT` にした。ワークスペースを消すと許可は消えるが、トークンは残る。ID を使い回すと、残ったトークンが別の人の許可として通ってしまうためである。トークンの `client_id` と許可の `client_id` が同じことも確かめる。
  - Task は、作った許可からだけ読める、または取り消せるようにした（`TaskManager` はゲートウェイ全体で一つのため）。
  - VM が止まっていれば、セッションとジョブのツールは VM を起動せずに答える。
  - OAuth の記録が読めなくても、ゲートウェイは MCP だけを無効にして起動する。
- **テストで確かめたこと**：
  - 再起動をまたいでリフレッシュトークンと登録したクライアントが使えることを、Rust のテストで確かめる。
  - VM のテストでは、Tasks を申告するクライアントが止まった VM に `exec` し、`tasks/get` で完了まで追う。ほかに、時間切れ、閉じたセッションのコマンドが残らないことを確かめる。
  - `web/e2e` で、ブラウザで同意して戻り先に `code` が付くこと、Connections に出て取り消せることを確かめる。
- **確かめていないこと**：本物のチャットの AI（claude.ai など）からの接続。

## 段階 30：チャットの AI の MCP にファイルとポートの公開のツールを足す

段階 29 では、ファイルの読み書きのツールと、公開したポートのツールを入れなかった。
シェルでもできるが、チャットの AI はファイルの読み書きを `exec` の引用符とヒアドキュメントで組み立てることになり、間違えやすい。
起動したサーバーを人に見せる手段もなかった。
この段階では、ゲートウェイの `/mcp`（チャットの AI 向けで、VM の中の `chloe-ask` ではない）に、この二つのツールを足す。

### 決めたこと（2026-12-06）

- **ポートの公開**：段階 23 のプレビューのプロキシ（`[api] proxy_url`）を使う。`port_publish`、`port_list`、`port_unpublish` は、`chloe-ask port` と同じ `Ports` を、許可のワークスペースに対して呼ぶ。データベースを変えるだけなので、止まっている VM を起動しない（URL を開けば起動する）。
  - URL はワークスペースのメンバーがブラウザで開くものであり、チャットの AI 自身は開けない。ツールの説明に、サーバーの動作は `exec` で `curl localhost:PORT` を使って確かめるように書く。
  - `proxy_url` がなければ、公開せずに断る。
  - これまでは「公開は VM の中からだけ」としていたが、許可はワークスペースに結び付いており、`exec` から `chloe-ask port publish` を呼べば同じことができる。そのため、MCP からの公開も認める。
- **ファイルの読み書き**：guest-agent に新しい要求は足さない。今ある `Exec` で、VM の利用者（`user`）として短い `sh -c` を動かす。読むときは `tail -n +N`、書くときは `cat > "$1"` を使う。パスはスクリプトに埋め込まず、引数で渡す。
  - こうすると、ファイルの持ち主とパーミッションはシェルで作ったときと同じになり、古いイメージでも動く。標準入力に分けて送るので、フレームの上限（1 MiB）にも当たらない。
  - 読むときは行の範囲（`offset`、`limit`、既定 2,000 行）で返し、一回に 256 KiB までとする。上限で切れた行は次に回し、続きの `offset` を返す。中身は信用できない文として区切る。
  - MCP では中身を文字列で渡すので、UTF-8 でないものと NUL を含むものは断り、`exec` を使うように返す。
  - 書くときは内容を丸ごと置き換え（1 MiB まで）、足りないディレクトリを作る。その場で上書きするので、途中で失敗すると書きかけのまま残る。
  - 通常のファイルでないもの（FIFO、デバイス）は断る。開いたまま止まり、VM が止まらなくなるためである。そのうえ、一回の呼び出しを 2 分で打ち切る。
  - 止まっている VM は起動する。シェルのツールと同じく、Tasks に対応したクライアントには Task として返す。
- **監査の記録**：ほかのツールと同じく入力だけを残す。`file_write` はパスとバイト数だけで、中身は残さない。
- **許可の範囲は変えない**：スコープは `shell` のままにする。`exec` で同じことがもともとできるうえ、スコープを足すと、登録したクライアントが同意し直すことになる。同意の画面の説明だけを変えた。
- **入れないもの**：一部を置き換える編集のツール（`file_edit`）、ディレクトリの一覧（`exec` の `ls` で足りる）、バイナリのファイル。

### 結果（2026-12-06）

- ツールは `crates/chloe-gateway/src/mcp/tools/` の `files.rs` と `ports.rs` に分けた。rmcp の `#[tool_router(router = ...)]` で作った三つのルーターを足し合わせ、`#[tool_handler(router = self.tool_router)]` で使う。
- Rust のテストで、行の範囲、上限で切れた行、ファイルの末尾より後、バイナリと UTF-8 でないもの、パスの確認、三つのルーターがすべてのツールを出すことを確かめる。
- `images/guest/dev/test-all.sh mcp` に、相対パスに書いて持ち主が `user` になること、行の範囲で読むこと、無いファイル、FIFO を断ること、256 KiB の上限で続きを返すこと、公開、一覧、取り消しを足した（47 項目）。すべて通った。

## 段階 18 以降の進め方

段階 18 以降は、各段階に入るときに、この文書に手順を書き足してから実装する。
段階 2 の結果によって段階 4 の設計（HTTP/2 の扱い、差し替えの位置など）が変わりうるので、先に細かく決めない。
