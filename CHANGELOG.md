# Changelog

## [0.8.1](https://github.com/f0reachARR/chloe/compare/v0.8.0...v0.8.1) (2026-12-07)


### Bug Fixes

* **gateway:** serve /mcp statelessly so clients cannot lose a session ([#34](https://github.com/f0reachARR/chloe/issues/34)) ([eff6e24](https://github.com/f0reachARR/chloe/commit/eff6e246d4d612b6d25e5b40c80151902e333db9))

## [0.8.0](https://github.com/f0reachARR/chloe/compare/v0.7.0...v0.8.0) (2026-12-07)


### Features

* **runner:** allow internal destinations from runner namespaces ([#32](https://github.com/f0reachARR/chloe/issues/32)) ([07fcbe7](https://github.com/f0reachARR/chloe/commit/07fcbe797b43583fa44a4d0a1c6eb829b5348846))

## [0.7.0](https://github.com/f0reachARR/chloe/compare/v0.6.3...v0.7.0) (2026-12-07)


### Features

* **gateway:** add file and port tools to the chat AI MCP server ([#30](https://github.com/f0reachARR/chloe/issues/30)) ([64d36ef](https://github.com/f0reachARR/chloe/commit/64d36efd31eeae108aa3b87804ce252049af3856))

## [0.6.3](https://github.com/f0reachARR/chloe/compare/v0.6.2...v0.6.3) (2026-12-06)


### Bug Fixes

* **gateway:** send no SSE priming event on /mcp, which Gemini cannot parse ([#28](https://github.com/f0reachARR/chloe/issues/28)) ([4e8b41f](https://github.com/f0reachARR/chloe/commit/4e8b41f0d99e409ab1594364c3e3c0fa495c93e7))

## [0.6.2](https://github.com/f0reachARR/chloe/compare/v0.6.1...v0.6.2) (2026-12-06)


### Bug Fixes

* **gateway:** give MCP clients that register without a scope the shell scope ([#26](https://github.com/f0reachARR/chloe/issues/26)) ([8ec413b](https://github.com/f0reachARR/chloe/commit/8ec413b35b22c968a34b7500540e784e1abf66cb))

## [0.6.1](https://github.com/f0reachARR/chloe/compare/v0.6.0...v0.6.1) (2026-12-06)


### Bug Fixes

* stop the web UI from answering MCP, OAuth and unknown paths ([#24](https://github.com/f0reachARR/chloe/issues/24)) ([0614b1e](https://github.com/f0reachARR/chloe/commit/0614b1e8e10f5051bf3231769680b8bdd6d99abc))

## [0.6.0](https://github.com/f0reachARR/chloe/compare/v0.5.0...v0.6.0) (2026-12-06)


### Features

* MCP server for chat AIs to operate a workspace shell ([#22](https://github.com/f0reachARR/chloe/issues/22)) ([c8367a3](https://github.com/f0reachARR/chloe/commit/c8367a308af5f474cbb080386b0225d770401d0e))

## [0.5.0](https://github.com/f0reachARR/chloe/compare/v0.4.0...v0.5.0) (2026-11-30)


### Features

* **policy:** add path and query conditions to secret inject rules ([#20](https://github.com/f0reachARR/chloe/issues/20)) ([b722596](https://github.com/f0reachARR/chloe/commit/b72259696a3159c8cfb0776b244584741cf0158b))

## [0.4.0](https://github.com/f0reachARR/chloe/compare/v0.3.0...v0.4.0) (2026-11-29)


### Features

* **gateway:** keep Host as the public host for --keep-origin ports ([#18](https://github.com/f0reachARR/chloe/issues/18)) ([531d9c1](https://github.com/f0reachARR/chloe/commit/531d9c1fb26a38dda4df8c7a469ad08e19df4e6c))

## [0.3.0](https://github.com/f0reachARR/chloe/compare/v0.2.0...v0.3.0) (2026-11-29)


### Features

* **gateway:** add --keep-origin to pass a published page's own Origin unchanged ([#17](https://github.com/f0reachARR/chloe/issues/17)) ([c476ccb](https://github.com/f0reachARR/chloe/commit/c476ccba2b24c6d4e489155c155fc3c94ea68692))


### Bug Fixes

* **ci:** リリース時に web/openapi.json の版も release-please で上げる ([#13](https://github.com/f0reachARR/chloe/issues/13)) ([67bbab6](https://github.com/f0reachARR/chloe/commit/67bbab691d371ab522d47fd3b8f0335a58ebd2ad))

## [0.2.0](https://github.com/f0reachARR/chloe/compare/v0.1.0...v0.2.0) (2026-11-02)


### Features

* **agent-proto:** ホストと guest-agent のあいだのプロトコルを追加 ([c3edc73](https://github.com/f0reachARR/chloe/commit/c3edc734a85a026076b44b161dc22d717a8b45db))
* **agent-proto:** 接続を送信側と受信側に分けられるようにする ([83b1ad4](https://github.com/f0reachARR/chloe/commit/83b1ad41dcb5f4628714648797d15886facb88d1))
* **ask:** chloe-ask port と MCP の publish_port で、VM の中のサーバーを公開して URL を受け取る ([a9fcfc5](https://github.com/f0reachARR/chloe/commit/a9fcfc54074247ad2a2a8a456ec42be281f3acda))
* **ask:** VM の中から依頼を出して答えを待つ chloe-ask (CLI と rmcp の MCP のサーバー、利用者の設定への登録) を足す ([f4897ed](https://github.com/f0reachARR/chloe/commit/f4897eda3276a811d4ea5f414b8edeb8edc13521))
* **audit:** プロキシの要求の記録の型と、ログの末尾を読む処理を置く ([b8ca8a2](https://github.com/f0reachARR/chloe/commit/b8ca8a29f038cc4fb88debb68e47d4005d1a133d))
* **controller:** chloe-node のホストにランナーを置く ClusterBackend を足す (段階 9d) ([e3bfd14](https://github.com/f0reachARR/chloe/commit/e3bfd144186d1a1e73fb3c298195f7ffe873d5ec))
* **controller:** Organization と team の設定の層を重ねて方針を作る (段階 8c) ([60687c6](https://github.com/f0reachARR/chloe/commit/60687c6351b614ddca2f00f29a4342122ad536be))
* **controller:** SSH の公開鍵を利用者に結び付けて覚える ([22404d1](https://github.com/f0reachARR/chloe/commit/22404d1d3c6ae10543fcf114f643d0801975811c))
* **controller:** VM の中から公開したポートを、問い合わせ用ソケットで受けてデータベースに置く ([850aeb1](https://github.com/f0reachARR/chloe/commit/850aeb1434111b91bb998cac0c7fdc94bac77833))
* **controller:** Web の画面のセッションと一度だけ使えるログインのコード、作業中かを時間を区切って尋ねる操作を足す ([1c19b20](https://github.com/f0reachARR/chloe/commit/1c19b20e2bc9b6bd6bf2289facee3eaffadcf6d3))
* **controller:** エージェントからの依頼を残し、問い合わせ用ソケットで受け、待つあいだランナーを止めない ([ce5c090](https://github.com/f0reachARR/chloe/commit/ce5c090e56c4d554c25fa732dd894b5eb69cb413))
* **controller:** シークレットの定義と登録の本文の型をスペックに出す ([3558fd6](https://github.com/f0reachARR/chloe/commit/3558fd66e6f78d0aa9740a488f64de11e02abccb))
* **controller:** プロキシのホストへ戻すコードと、Web の画面のセッションに結び付いたプロキシのセッションを置く ([6dce59e](https://github.com/f0reachARR/chloe/commit/6dce59e83afd6833257770b3579b1b268c9e76d1))
* **controller:** ランナーごとの問い合わせ用ソケットで本物の値に答える ([943a8b7](https://github.com/f0reachARR/chloe/commit/943a8b75d62c5ddde373f615f36c643bdfe41273))
* **controller:** ランナーのプロキシのログの末尾を読む操作を足す ([9d1d14a](https://github.com/f0reachARR/chloe/commit/9d1d14aa2783645fe356022385849a65afb8304c))
* **controller:** ランナーの状態 (ディスク) を消せるようにする ([50861fb](https://github.com/f0reachARR/chloe/commit/50861fb1f5977a52a5aff6f8ef79cfc425ec8518))
* **controller:** ランナーを systemd の unit で動かす実装を足す ([5518904](https://github.com/f0reachARR/chloe/commit/55189045168d1a70d65ad0ea7b8772ab146eedaf))
* **controller:** ワークスペースごとに VM の大きさと停止までの時間を記録し、ランナーに渡す ([82ccd0f](https://github.com/f0reachARR/chloe/commit/82ccd0fe90965fe2b12c6e1f1b3e9bc0dc552ea7))
* **controller:** ワークスペースごとにディスクの大きさを記録する ([7ca76e7](https://github.com/f0reachARR/chloe/commit/7ca76e76781a25fd3b1d96da5959c2b897ead97c))
* **controller:** ワークスペースとランナーの管理をライブラリとして追加 ([3174387](https://github.com/f0reachARR/chloe/commit/3174387f6d0dc82c39b5b19f0b48b131e3fcb0cb))
* **controller:** ワークスペースの名前とホスト名をゲストの環境変数で渡す ([7c9d2e3](https://github.com/f0reachARR/chloe/commit/7c9d2e32f869dd7f35da3783e6c4fc4604b3e624))
* **controller:** ワークスペースの規則に版を持たせ、版が合うときだけ置き換えられるようにする ([72e7091](https://github.com/f0reachARR/chloe/commit/72e709112fd5a673b3ac76a704d55eb53f1d16ad))
* **controller:** 作業中のエージェントを待つ停止と、ランナーの reconcile を追加 ([3b2736a](https://github.com/f0reachARR/chloe/commit/3b2736a5072069caf39b80291654c89f3e4eb07d))
* **controller:** 共通の方針にパスの規則を書けるようにする ([f3e9c14](https://github.com/f0reachARR/chloe/commit/f3e9c144689a0339f97d3fa4ee015f97ab2cb7b1))
* **controller:** 動いているランナーの方針と本物の値を作り直して送れるようにする ([00aa610](https://github.com/f0reachARR/chloe/commit/00aa61012efa3985c212f3ff1df5280db916fe85))
* **controller:** 定義のファイルにプレースホルダーを入れ、起動時は設定用のドライブで、更新時は guest-agent に送って VM に置く ([4e4c417](https://github.com/f0reachARR/chloe/commit/4e4c417ac0692f63321561bc9532e1e9d94cc9ce))
* **controller:** 持ち主の設定にも版を持たせ、版が合うときだけ置き換えられるようにする ([9f2a80d](https://github.com/f0reachARR/chloe/commit/9f2a80d7f9192a127cd74ec3eb634d61a1ba6dcb))
* **controller:** 接続ごとに発行するシークレットをランナーに渡せるようにする ([2194760](https://github.com/f0reachARR/chloe/commit/2194760f70705ec0f6c6829ee03b6555c6669a7b))
* **controller:** 登録した定義でシークレットを VM に渡し、差し替えと署名の規則を作る ([7d7c29f](https://github.com/f0reachARR/chloe/commit/7d7c29f51387478b7088e6155361a10a84ea6b38))
* **controller:** 管理 API のトークンを置く (段階 9e) ([fa6123c](https://github.com/f0reachARR/chloe/commit/fa6123c079adb1cd32aa1e36bf932eda1df5ca29))
* **controller:** 組み込みの種類を GitHub のトークンだけにし、ほかは例の定義にする ([af0a854](https://github.com/f0reachARR/chloe/commit/af0a85425fcf3b921413176894f7bb96ac65ecb8))
* **deploy:** ホストに配置するための設定の例と systemd の unit を置く ([5929dc3](https://github.com/f0reachARR/chloe/commit/5929dc30ec085ad653ec70bdb986ced516eb817b))
* **deploy:** ランナーを systemd の unit で動かす unit とスクリプトを置く ([99cc180](https://github.com/f0reachARR/chloe/commit/99cc180e7910a63cbb118ea12cc08aa5b885f139))
* **deploy:** 設定の例のランナーを systemd にし、状態の置き場所をそろえる ([1f20c4d](https://github.com/f0reachARR/chloe/commit/1f20c4d4d9d80ba1de6d5e420038887167e4f231))
* Device Flow のコードを Enter を押してから作る ([e25327c](https://github.com/f0reachARR/chloe/commit/e25327c2b372fd3bec7d46cec717480e79c2e173))
* **egress:** ask.chloe.internal の /v1/ports で、ポートの公開をコントロールプレーンへ届ける ([9c21f5c](https://github.com/f0reachARR/chloe/commit/9c21f5c5f9ce3b9c16bd3b83fd1ac7068a572498))
* **egress:** ask.chloe.internal の依頼を問い合わせ用ソケットへ送り、遮断の応答に許可の頼み方を書く ([02e41be](https://github.com/f0reachARR/chloe/commit/02e41bef5214aebc77be623ff10268b5e936d503))
* **egress:** rama による透過型の MITM プロキシを追加 ([af7df61](https://github.com/f0reachARR/chloe/commit/af7df61043f148c8c1f4eed7da8dd8fc80e30d00))
* **egress:** WebSocket の中継に対応する ([dbeea9e](https://github.com/f0reachARR/chloe/commit/dbeea9ea05aa050e6376db70f8ed903f2914dc7f))
* **egress:** 差し替えのたびに本物の値を問い合わせ、すぐに捨てる ([3d78e70](https://github.com/f0reachARR/chloe/commit/3d78e7062684f570e74570341b365a708b25470f))
* **egress:** 方針と本物の値を動いたまま入れ替える制御用ソケットを追加 ([d4b2865](https://github.com/f0reachARR/chloe/commit/d4b28659284f61faea08bccf6fe4bee0c2a8f269))
* **egress:** 要求の記録に応答の本文の大きさとかかった時間を足し、型を chloe-audit から使う ([0887083](https://github.com/f0reachARR/chloe/commit/0887083ea1e707b014b890d6768a3f2c63617354))
* **gateway:** chloe inbox で依頼を見て、承認し、断り、答える ([33942f1](https://github.com/f0reachARR/chloe/commit/33942f1323a59f4deae09a2aaa51bacb865e975e))
* **gateway:** chloe whoami と chloe key list|rm を足す ([6248308](https://github.com/f0reachARR/chloe/commit/6248308352896a941da5811516ecbd41164f81e7))
* **gateway:** chloe ws log と管理 API で、ワークスペースの HTTP の要求のログの末尾を見る ([3c776e2](https://github.com/f0reachARR/chloe/commit/3c776e20f30d78163bb392317c25a8335ff54bd1))
* **gateway:** Device Flow は一つの接続で一度だけ行い、やり直しは接続し直させる ([d64c487](https://github.com/f0reachARR/chloe/commit/d64c48776877ed02fc6b6e2260b93a76f268e717))
* **gateway:** GitHub App による所属の確認、GitHub のトークン、Device Flow を追加 ([5148612](https://github.com/f0reachARR/chloe/commit/5148612ccf3f6aa858c63719e7294b96c36ab534))
* **gateway:** GitHub のトークンを問い合わせのたびに答える ([d679b8b](https://github.com/f0reachARR/chloe/commit/d679b8bfd1ab0e97614ce4c45ffcf7f9fc64eaa9))
* **gateway:** GitHub のトークンを渡す環境変数と宛先を設定で変えられるようにする ([61a3fc2](https://github.com/f0reachARR/chloe/commit/61a3fc2e7981be765a076340d6fa0eddbcdda86c))
* **gateway:** GitHub の公開鍵で認証する SSH の入口を追加 ([bb9af98](https://github.com/f0reachARR/chloe/commit/bb9af984991c380cd26ed36181adf650333df48d))
* **gateway:** Organization と team の設定とシークレットを管理コマンドで変える (段階 8c、8d) ([39d6d66](https://github.com/f0reachARR/chloe/commit/39d6d66f44e8cc14c74617cd276cd96ad37a47ca))
* **gateway:** ssh -t で chloe だけを実行すると管理の TUI を開く ([ba80167](https://github.com/f0reachARR/chloe/commit/ba801679baf7816f27c3dd1504b5599704329bf3))
* **gateway:** ssh &lt;ホスト&gt; 'コマンド' をログインシェルで動かす ([25ba97b](https://github.com/f0reachARR/chloe/commit/25ba97b35edd0a6c6f53a51d742d1ffd9dc8bdca))
* **gateway:** SSH のポート転送 (ssh -L) に対応する ([5735353](https://github.com/f0reachARR/chloe/commit/57353534f3b2ff1354a0c869438c824e7341e4e7))
* **gateway:** SSH の接続で Device Flow を必須にし、予約したユーザー名で鍵から利用者を決める ([be94fd4](https://github.com/f0reachARR/chloe/commit/be94fd4b8d8caa99ddbeab0c9b34fd4a5f053748))
* **gateway:** TUI の Inbox タブで依頼を見て答え、依頼が出たら読み直して知らせる ([5730b19](https://github.com/f0reachARR/chloe/commit/5730b193f248bdb88dc199087ae1dfa4b2e1bd4b))
* **gateway:** TUI の Workspaces タブの l で、HTTP の要求のログを見る ([fe0c36e](https://github.com/f0reachARR/chloe/commit/fe0c36e26a1675bccc0fbb16af6d672f6df45987))
* **gateway:** Web の画面のセッションからシークレットを登録できるようにし、一覧に定義、持ち主に変えられるか、シークレットの雛形の経路を足す ([81d5c43](https://github.com/f0reachARR/chloe/commit/81d5c435fb3046a5211741b7804e5f595a40e7cf))
* **gateway:** Web の画面のログイン (GitHub と chloe web login)、cookie での管理 API、依頼の出来事の SSE、作業中かの表示を足し、経路を /api にまとめる ([90771cc](https://github.com/f0reachARR/chloe/commit/90771ccf64b27a3d6eb6556178feefa82e502c2c))
* **gateway:** Web の端末の WebSocket (/api/v1/workspace-terminal) で、ワークスペースのシェルを中継する ([187d9d7](https://github.com/f0reachARR/chloe/commit/187d9d7468324ec5385fb351bcbf279ac3d2beb1))
* **gateway:** Web 端末で ping のフレームを受けて pong を返す ([851aaa8](https://github.com/f0reachARR/chloe/commit/851aaa83f6bd879ab5208f35bdbe6aa3b6c0826e))
* **gateway:** ws disk と ws create でディスクの大きさを指定する ([5bd94d0](https://github.com/f0reachARR/chloe/commit/5bd94d0ff2360eff556a665058cbf5197b172783))
* **gateway:** ws machine と ws idle で VM の大きさと停止までの時間を変える ([d289bf1](https://github.com/f0reachARR/chloe/commit/d289bf159ca0f78226d5d9040ace0e98c5f66dcf))
* **gateway:** X-Forwarded-Proto を、公開の URL ではなく VM の中のサーバーとの話し方に合わせる ([a723e6e](https://github.com/f0reachARR/chloe/commit/a723e6e4b1cb57b9544555868ad2ce67f062902f))
* **gateway:** インストールトークンの範囲を設定で絞る (段階 8e) ([8a19334](https://github.com/f0reachARR/chloe/commit/8a193349419bd5dca24152dbb85328925df8c561))
* **gateway:** シークレットの画面で、差し替えの規則にユーザー名の欄を書けるようにする ([c333a6c](https://github.com/f0reachARR/chloe/commit/c333a6c5a940b7b90260791323c369d50dab69d8))
* **gateway:** シークレットを定義つきで登録し、定義を見られるようにする ([46eeb1a](https://github.com/f0reachARR/chloe/commit/46eeb1a7ea26ab64f6dd91d94fa84917016cf8e2))
* **gateway:** そのページ自身からの要求の Origin を、VM の中で開いたときと同じ localhost:&lt;ポート&gt; に書き換える ([14ecbd0](https://github.com/f0reachARR/chloe/commit/14ecbd0a6b2101fe4c26f943f3fc350627307f9c))
* **gateway:** ワークスペースで効く規則を返す経路と、規則の ETag と If-Match を足す ([f54fe73](https://github.com/f0reachARR/chloe/commit/f54fe73b229dc709aa6015b45fe6c878ff6f6b82))
* **gateway:** ワークスペースとランナーを controller で管理する ([b59b060](https://github.com/f0reachARR/chloe/commit/b59b060bb0bd3bac3c2b9a02e75bd19ed8d1bb25))
* **gateway:** ワークスペースを書かずに端末で入ったら、入るワークスペースを選ばせる ([01e6840](https://github.com/f0reachARR/chloe/commit/01e68405404a093bffc1fc26b961e1f6966234ea))
* **gateway:** ワークスペースを消すときにディスクも消すかを選べるようにする ([453272e](https://github.com/f0reachARR/chloe/commit/453272e2ba227f6656ba98ba1c52615b99454b3e))
* **gateway:** 依頼の一覧、詳細、答えの操作を足し、通信の許可の承認でワークスペースの規則に足す ([9c0ba60](https://github.com/f0reachARR/chloe/commit/9c0ba60ce05129d2ebbee17e3ea4ec944cb54670))
* **gateway:** 値を書かなかった欄に今の値を使い、定義だけを変えられるようにする ([9dfb132](https://github.com/f0reachARR/chloe/commit/9dfb13285a2abecd246f2dc89d244f09a4b7158a))
* **gateway:** 入るワークスペースを選ぶ画面を足す ([c1e3193](https://github.com/f0reachARR/chloe/commit/c1e31931316626e26df6714080265a67445a82d4))
* **gateway:** 入れる持ち主の一覧の経路を足し、所属する Organization のワークスペースのない team も持ち主の候補にする ([18cff52](https://github.com/f0reachARR/chloe/commit/18cff528284f589359404ab57892f2e3d7f6a274))
* **gateway:** 公開したポートの一覧と取り消しを、管理 API と chloe ws ports、chloe ws unpublish に足す ([633937d](https://github.com/f0reachARR/chloe/commit/633937dcdf7f84703abcdb84a1beacb36a935609))
* **gateway:** 公開したポートへの中継で、利用者の IP アドレスを X-Forwarded-For の末尾に足す ([fef6210](https://github.com/f0reachARR/chloe/commit/fef6210ee6f6bb30ac0a3dd10e7ae735c695171f))
* **gateway:** 公開したポートを、ワークスペースとポートごとのホストで中継し、Web の画面のログインで開けるようにする ([cfeb672](https://github.com/f0reachARR/chloe/commit/cfeb67270e560231ce890e17f9f2c3b0abd8164b))
* **gateway:** 動いているランナーの GitHub のトークンとシークレットを更新して送る ([7022c8c](https://github.com/f0reachARR/chloe/commit/7022c8c25b790e27950d4d10d8400ccf37617227))
* **gateway:** 監査ログを JSON Lines で残す ([88dcda0](https://github.com/f0reachARR/chloe/commit/88dcda0c5139426e377c5e0ad0d0d465383fa139))
* **gateway:** 管理 API とログインの OpenAPI のスペックを utoipa で出し、chloe-gateway openapi で web/openapi.json に書き出す ([7985f4c](https://github.com/f0reachARR/chloe/commit/7985f4cbbf8f8d5d0ca97384aefe39804b4fdcdb))
* **gateway:** 管理 API の /v1/asks で依頼を見て答える ([7a27d26](https://github.com/f0reachARR/chloe/commit/7a27d263e6cf1057e6963d580d64e6c1750403f4))
* **gateway:** 管理の操作を HTTP(S) の API でも行えるようにする (段階 9e) ([84c7678](https://github.com/f0reachARR/chloe/commit/84c7678bdfceb76d7e8b451e18bfe3b2ad12af58))
* **gateway:** 複数のホストにランナーを置くコントロールプレーンにする (段階 9d) ([80106f2](https://github.com/f0reachARR/chloe/commit/80106f226a6f28845ece5b902718e18e61b80368))
* **gateway:** 設定の層の一覧と層で効く規則の経路を足し、持ち主の設定にも ETag と If-Match を付ける ([a83dbc7](https://github.com/f0reachARR/chloe/commit/a83dbc7e1ac36a84f08b621f4b75f5784f8367a7))
* **gateway:** 起動時と定期的にランナーを reconcile する ([e2d4ea5](https://github.com/f0reachARR/chloe/commit/e2d4ea5cb205d600f0aa0c6693100f595edfd4b1))
* **github:** client secret があれば、Web のフローの承認の URL とコードの交換を使えるようにする ([398f658](https://github.com/f0reachARR/chloe/commit/398f658b37634c61af049da98c5200db54d835b8))
* **github:** GitHub App による認証と所属の確認を追加 ([a60e288](https://github.com/f0reachARR/chloe/commit/a60e288f57d494b82c712b05857d0052b935e764))
* **github:** organizations で使う Organization を限る ([6145c70](https://github.com/f0reachARR/chloe/commit/6145c70e1f4597431ba1ff9b640f1ccfcb7cf3df))
* **github:** アプリをインストールしたすべての Organization を使う (段階 8a) ([cdea97c](https://github.com/f0reachARR/chloe/commit/cdea97c893a344d7be656c1ae1b3993cffcb7cb0))
* **github:** インストールした Organization の team の一覧を読み、しばらく覚えておく ([11afe04](https://github.com/f0reachARR/chloe/commit/11afe041329e673dabd897eb1a207a8912e59058))
* **github:** ユーザートークンがまだ使えるかを判定する ([8b07b8b](https://github.com/f0reachARR/chloe/commit/8b07b8bfa03d09722ad652a72e2c6a557a1f5ec3))
* **guest-agent:** vsock でプロセスの実行を受け付けるエージェントを追加 ([b46aa0b](https://github.com/f0reachARR/chloe/commit/b46aa0b7c216488d1d3ad8c52cd28230cb3e6cd4))
* **guest-agent:** エージェントが作業中かを答える ([b46ec88](https://github.com/f0reachARR/chloe/commit/b46ec8833291a7b81619b241c7d8011e2b3b4c6f))
* **guest-agent:** ランナーが渡した環境変数をすべてのプロセスに入れる ([ef6b3b9](https://github.com/f0reachARR/chloe/commit/ef6b3b986adec4620e69ef366a0544eed5160550))
* **guest:** chloe-ask をルートファイルシステムに入れ、ログインで Claude Code と Codex に登録する ([9988f2d](https://github.com/f0reachARR/chloe/commit/9988f2d33bff1e264da74316f6199dcfa186dbd3))
* **guest:** Claude Code と Codex のフックでエージェントの作業を記録する ([b379705](https://github.com/f0reachARR/chloe/commit/b379705678539c253b3c0a4b8beefc12ad1b69c8))
* **guest:** git が GitHub に HTTPS とプレースホルダーのトークンでつなぐようにする ([8d612a5](https://github.com/f0reachARR/chloe/commit/8d612a51458cda0b0beced8622fa274a4bb13a0a))
* **guest:** rootfs に guest-agent を入れ、シリアルコンソールの自動ログインを外す ([9695696](https://github.com/f0reachARR/chloe/commit/9695696c42bd46003ec1e012f929b51dc300340b))
* **guest:** VM から 80 番と 443 番のほかへの接続を、捨てずにすぐ断る ([7c5876f](https://github.com/f0reachARR/chloe/commit/7c5876fa13eedfc6dc94a9d053d579b488627e2f))
* **guest:** ゲストカーネルのビルドを追加 ([472ccc2](https://github.com/f0reachARR/chloe/commit/472ccc25073cb36417159a2958e8545508d9fb56))
* **guest:** ゲストの rootfs のビルドを追加 ([459e239](https://github.com/f0reachARR/chloe/commit/459e239def12184d91ea789d8cb40c15ff70c802))
* **guest:** ゲストのイメージから Claude Code と Codex を外し、mise を入れる ([d5f512f](https://github.com/f0reachARR/chloe/commit/d5f512fef0fd0ded5611421d92049d008102fe25))
* **guest:** ホスト名をワークスペースの名前にする ([9753501](https://github.com/f0reachARR/chloe/commit/9753501c5529e2f086e5b9b779f6f5cabe2af422))
* **guest:** ランナーがディスク、設定用ドライブ、ルートのモードを用意する ([3702e3f](https://github.com/f0reachARR/chloe/commit/3702e3f047a30ab7ad6a5971bf03e4bb0290abee))
* **guest:** ランナーが渡すファイルを guest-agent が置き、渡さなくなったものを消す ([2d614f4](https://github.com/f0reachARR/chloe/commit/2d614f40f93260303134ea296056dd3c0734ba2c))
* **guest:** ランナーの DNS を許可リストの名前に絞る ([cfd204c](https://github.com/f0reachARR/chloe/commit/cfd204c38f1226afb2f77c0a4df43c4d9a579ac4))
* **guest:** 設定用ドライブの読み込みとルートの保持の切り替えを追加 ([741f75f](https://github.com/f0reachARR/chloe/commit/741f75f6bfbae92a334fd7bd7cfbdc8c922f4656))
* **guest:** 許可リストにない名前に、上流に問い合わせずにプロキシのアドレスを答える ([8337404](https://github.com/f0reachARR/chloe/commit/8337404c6dbd58c0e064f88d8690e211363dde03))
* **guest:** 透過プロキシによる通信の検証環境を追加 ([735cc2b](https://github.com/f0reachARR/chloe/commit/735cc2b8e80f38f06e2045aa292aa39ceddf5214))
* **guest:** 開発用の VM 起動スクリプトと確認スクリプトを追加 ([853f057](https://github.com/f0reachARR/chloe/commit/853f05776d5c685ebd107b412d0203a39641d0d1))
* **guest:** 開発用ランナーのプロキシを chloe-egress に切り替える ([6cf1de5](https://github.com/f0reachARR/chloe/commit/6cf1de5b7c3d090c7e04b5fc20241cb74be6612f))
* **mtls:** コントロールプレーンと chloe-node の相互 TLS の部品を足す (段階 9b) ([2ebc1d6](https://github.com/f0reachARR/chloe/commit/2ebc1d64e18f57f46ab2d830de52562ffef4c065))
* **node:** ランナーのプロキシのログの末尾を返す API を足す ([ead6e4b](https://github.com/f0reachARR/chloe/commit/ead6e4b062e6a1a6a7950026f6816f380d8156ac))
* **node:** ランナーのホストの常駐プロセス chloe-node を足す (段階 9c) ([4c076ba](https://github.com/f0reachARR/chloe/commit/4c076ba4ce641f074c46f56a06785a877f6dffae))
* **packaging:** lintian の警告をパッケージごとの override で抑え、段階 12 の結果を書く ([c313e22](https://github.com/f0reachARR/chloe/commit/c313e226a439571a61b9efd76f144dd8a892106a))
* **packaging:** Ubuntu の deb を作る ([60697b2](https://github.com/f0reachARR/chloe/commit/60697b2ee011754768570f540978c1880066136c))
* **policy:** ask.chloe.internal への要求を、許可リストによらず依頼として扱う ([07bf742](https://github.com/f0reachARR/chloe/commit/07bf7422d2e542bd7b79038464f4596c7d429ed0))
* **policy:** basic-password で、Basic 認証のユーザー名もプレースホルダーなら本物に差し替えられるようにする ([dbb5413](https://github.com/f0reachARR/chloe/commit/dbb54135846d05a74babd8f8936469b54f6431c5))
* **policy:** プレースホルダーの鍵で作った AWS SigV4 の署名を本物の鍵で作り直す ([73f2e62](https://github.com/f0reachARR/chloe/commit/73f2e6241dd95d35d985afc2adbb62fc7abcaa54))
* **policy:** 宛先、メソッド、パスで要求を絞る規則を追加 ([551c515](https://github.com/f0reachARR/chloe/commit/551c5150c3260cb946185d77a65a5180b008c145))
* **policy:** 方針の設定を書き出せるようにする ([4aeb380](https://github.com/f0reachARR/chloe/commit/4aeb38091e70ce939fc4f8422f4f26d9a8f35e5f))
* **policy:** 許可リストと中継のみの宛先を規則にまとめる ([a15bd40](https://github.com/f0reachARR/chloe/commit/a15bd409752e00ed914afed24d613512cadae268))
* **policy:** 許可リストと差し替え規則の判定を追加 ([c047e1c](https://github.com/f0reachARR/chloe/commit/c047e1c8031c63fab2b96ec31c3f9daa42b7ab63))
* **runner:** vsock 越しに VM のシェルとコマンドを扱う CLI を追加 ([446ae87](https://github.com/f0reachARR/chloe/commit/446ae87fdbde38a9c1f6e4954f255ec0512c5647))
* **runner:** 起動するときにディスクを記録した大きさまで広げる ([10a9e6d](https://github.com/f0reachARR/chloe/commit/10a9e6d856c702422d67b2e6227cf36995fffd7d))
* **secrets:** SecretDb を複製できるようにする ([4556ab8](https://github.com/f0reachARR/chloe/commit/4556ab8398155843cc51a5dda8735862e97d29fa))
* **secrets:** シークレットに定義を持たせ、定義を追加認証データに入れる ([34d50f9](https://github.com/f0reachARR/chloe/commit/34d50f920172152ce0fc99e63101cdb3ac474c09))
* **secrets:** シークレットの定義に、プレースホルダーを入れて VM に置くファイルを書けるようにする ([002d93b](https://github.com/f0reachARR/chloe/commit/002d93b7b7b96aa2b96cd22946c359b7841efbe5))
* **secrets:** 差し替えの規則に、Basic 認証のユーザー名として差し替える欄 (username_field) を書けるようにする ([0e1c968](https://github.com/f0reachARR/chloe/commit/0e1c9684147e4e43d0c36603b705a6aa5b874d3c))
* **secrets:** 暗号化したシークレットの保管と 1Password Connect のクライアントを追加 ([4fd32ec](https://github.com/f0reachARR/chloe/commit/4fd32ec4103f7691c8567403a56cdb87fa0cda7f))
* **terminal:** Web 端末で ping と pong を流し、黙った接続を切られないようにする ([e3a09b9](https://github.com/f0reachARR/chloe/commit/e3a09b903d31301b2c1c379dd7d6c67ce21ea8b6))
* **tui:** ワークスペースのディスクの大きさを画面で変える ([b838d7b](https://github.com/f0reachARR/chloe/commit/b838d7b3258b9d52e01aefbd0258a0a10d8cec97))
* VM の中で公開したポートを、ブラウザからランダムな URL で開けるようにする ([7af6394](https://github.com/f0reachARR/chloe/commit/7af6394a529546815c74269b980ebba306cdb179))
* **web:** React と Mantine の画面 (ログイン、Inbox、ワークスペースの状態) を PWA として足す ([36a5fb5](https://github.com/f0reachARR/chloe/commit/36a5fb595f92a5c2923e593c26f3c738dd5538df))
* **web:** Web の画面（Inbox とワークスペースの状態）を足す ([cc543a7](https://github.com/f0reachARR/chloe/commit/cc543a76d9e42d40c4b370ed94c528815585c295))
* **web:** Web の端末（SSH と同じシェル）と、画面の E2E を足す ([a55d072](https://github.com/f0reachARR/chloe/commit/a55d072b1c293bb86f4409d283fe03abe1a4e787))
* **web:** Web 端末から 30 秒ごとに ping のフレームを送る ([a916788](https://github.com/f0reachARR/chloe/commit/a9167889daf90edf57772c65a66b6e735ae80b81))
* **web:** Workspaces から持ち主を選んでワークスペースを作り、設定の Delete のセクションで名前を打ち込んで消せるようにする ([9dd492f](https://github.com/f0reachARR/chloe/commit/9dd492fb37245e53e95aec961281ef6066bc78a8))
* **web:** xterm.js の端末の画面 (/terminal) と、スマートフォンにないキーの列を足し、ワークスペースのカードから開く ([dafe69e](https://github.com/f0reachARR/chloe/commit/dafe69e8595f3c17d999ae137a6de843098d269f))
* **web:** ナビゲーションに Policies を足し、個人、Organization、team の設定 (規則、ルートの既定、トークンの範囲) を見て変えられるようにする ([6a13c72](https://github.com/f0reachARR/chloe/commit/6a13c7295bfe020f67f0b299dbcf9d586b0a0833))
* **web:** ナビゲーションに Secrets を足し、持ち主ごとのシークレットを見て、雛形か空から登録し、値の更新、定義の編集、削除ができるようにする ([fd69768](https://github.com/f0reachARR/chloe/commit/fd697687acd70233d028522a529229be79b72071))
* **web:** ワークスペースのカードに公開したポートのリンクと取り消しを出し、リンクでのログインのあと開こうとしたポートへ戻す ([d7cd9d7](https://github.com/f0reachARR/chloe/commit/d7cd9d7f0a63cc088284cbc89b99c78af7ccef29))
* **web:** ワークスペースの設定に Machine (大きさ、root、ディスク、止めるまでの時間、止める) と Ports のセクションを足す ([e0b8d39](https://github.com/f0reachARR/chloe/commit/e0b8d392182b0a073ab2529a38e3bbbe1283bd82))
* **web:** ワークスペースの設定に Policy のセクションを足し、効いている規則を見てワークスペースの規則を変えられるようにする ([98b696f](https://github.com/f0reachARR/chloe/commit/98b696fd6560fe596e5fbf9cd49255a62494297f))
* **web:** 端末のヘッダーに依頼、設定、起動し直す操作を置き、止まったワークスペースを失敗と分けて出す ([ee60af3](https://github.com/f0reachARR/chloe/commit/ee60af3836f78c45ae5a8daf8cb743f4d76c4aa0))
* **web:** 設定と依頼を、検索パラメーターで今の画面の上に重ねて開けるようにする ([8bfcc2a](https://github.com/f0reachARR/chloe/commit/8bfcc2a532f4a2f93d241cc66ef9e8a6b0e6eacf))
* ワークスペースごとの規則を持ち主の層のあとに重ねる ([778c057](https://github.com/f0reachARR/chloe/commit/778c0575ddc766d0f96efb1a990c483b7b71b3ba))
* ワークスペースの規則を chloe ws policy と管理 API で変えられるようにする ([267320a](https://github.com/f0reachARR/chloe/commit/267320a732a0ad6f7ad042188bbc606803608ab5))
* ワークスペースを選ぶ画面から管理の TUI を開けるようにする ([8d5c6a6](https://github.com/f0reachARR/chloe/commit/8d5c6a644fbffe70b71cb51ac181c2bebbc62c5b))
* 個人のワークスペースに利用者が規則を足せるようにする ([52bfec5](https://github.com/f0reachARR/chloe/commit/52bfec506bccddcb83dfdd4122cb9e72b1d3e456))
* 公開したポートのホスト名を、ワークスペースとポートではなくランダムな名前にする ([f79f059](https://github.com/f0reachARR/chloe/commit/f79f0595f1aba5ccf4469ff6b1a4db471a873594))
* 動いているワークスペースのプレースホルダーを入れ直す ([c4d7ab9](https://github.com/f0reachARR/chloe/commit/c4d7ab98f483b96c3eb5cbf74d9995b77085ede4))
* 管理の TUI に Rules タブを置き、スコープを選んで規則を編集する ([6b75d71](https://github.com/f0reachARR/chloe/commit/6b75d71eee85c9a1e31acdb5e75e7ace0ef55f79))
* 認証を通らない SSH の接続が多い接続元を ban する ([4463cbb](https://github.com/f0reachARR/chloe/commit/4463cbbee2c5035045dea3a74b58e6b50061aa44))


### Bug Fixes

* **agent-proto:** vsock への接続の待ち時間を tokio の時計で測る ([f3318bf](https://github.com/f0reachARR/chloe/commit/f3318bf0ed314f4142be4142ff7a6916d25dd8d6))
* **ask:** MCP の説明を、許可リストにない名前もプロキシに引けることに合わせる ([d6e27a7](https://github.com/f0reachARR/chloe/commit/d6e27a71b2a3a220f93954abe81689a391dd5bfb))
* **ask:** 名前を引かずに既定の経路のゲートウェイへつなぎ、許可リストにない名前は引けないことを MCP の説明に書く ([2d5cb3f](https://github.com/f0reachARR/chloe/commit/2d5cb3f7becc25600b16be06e9ca4ede715821ad))
* **controller:** IP アドレスの宛先の通信の許可を頼ませない ([04521e9](https://github.com/f0reachARR/chloe/commit/04521e9983255b46cc412ae58fe8fac2e64ae3af))
* **controller:** Organization と team の設定に中継のみの宛先を書けないようにする ([552a837](https://github.com/f0reachARR/chloe/commit/552a8379e4f9403420d976eb542cb6bf74e76c12))
* **controller:** reconcile が起動したばかりのランナーを片づけないようにする ([419163c](https://github.com/f0reachARR/chloe/commit/419163c91c1879e57088ee73d9d741c1212abef4))
* **controller:** ランナーを止めるとき、VM の再起動が始まるまで待つ ([0406b61](https://github.com/f0reachARR/chloe/commit/0406b612ea361f7f59aba54c71e853de0e589312))
* **controller:** 欄がいくつもあるシークレットの、答えない欄の値も消してから捨てる ([da4d430](https://github.com/f0reachARR/chloe/commit/da4d43035f11db711fe1e9a9cef5614106d1d950))
* **controller:** 複数のホストで、持ち主のないランナーを止め、置き場所のあるホストを消せないようにする ([6323f44](https://github.com/f0reachARR/chloe/commit/6323f44aa0d3ba5cf1d93ba527c3af72bdb46b36))
* **gateway:** /assets/ にないファイルは index.html にせず 404 を返す ([7e04d83](https://github.com/f0reachARR/chloe/commit/7e04d8388cc5f9bc1be760d3f13089d4c946ae1f))
* **gateway:** プロキシのホストで、ほかのサイトのページから cookie 付きで送らせた WebSocket と要求を断る ([4065f47](https://github.com/f0reachARR/chloe/commit/4065f47d01f0e73603fa6a582ca5795f33d20fd7))
* **gateway:** 監査ログのディレクトリがなければ作る ([580f505](https://github.com/f0reachARR/chloe/commit/580f505b2c550bd814bf56c260045c1987e56b0a))
* **gateway:** 管理の TUI を Esc で終わらないようにする ([f577fe1](https://github.com/f0reachARR/chloe/commit/f577fe1007e37089fe6bf81e64a4c9424ca0c4cd))
* **guest-agent:** 起動するプロセスに SHELL を渡す ([aa56dc5](https://github.com/f0reachARR/chloe/commit/aa56dc5df617300c8097b0dfc6db0c5513b5d6fc))
* **guest-agent:** 起動するプロセスに SHELL を渡す ([6e0637a](https://github.com/f0reachARR/chloe/commit/6e0637a229f8647b11bb09459633a9aac755c8ec))
* **guest:** chloe の中の名前を --host-record で答え、AAAA に NXDOMAIN を返さない ([ed1d1fe](https://github.com/f0reachARR/chloe/commit/ed1d1fe0db82d4aa05f6c2f48f21fc127ad43384))
* **guest:** rootfs を Firecracker で起動できるように直す ([96b6761](https://github.com/f0reachARR/chloe/commit/96b676175913af30d0e38756e5aeacb2afa334cd))
* **guest:** VM のサブネットを 172.29.0.0/30 に変え、DNS をランナーに向ける ([2375445](https://github.com/f0reachARR/chloe/commit/237544530fb90a5a7247dcece955e6182cd6b807))
* **guest:** ランナーが状態のディレクトリに root のファイルを残さないようにする ([de639a3](https://github.com/f0reachARR/chloe/commit/de639a32fc26d27a1d3514078c49f68535da016c))
* **guest:** 確認スクリプトの標準入力を閉じる ([f68270e](https://github.com/f0reachARR/chloe/commit/f68270ede05f7ef98fa0092a266e38a3cd046ec9))
* **guest:** 終わったエージェントの作業中の印を無視する ([7d69fd6](https://github.com/f0reachARR/chloe/commit/7d69fd63f0abe772fec5672371e363f90a9ac2b8))
* **policy:** チャンクに署名しない S3 のアップロードは署名を作り直して通す ([0324f19](https://github.com/f0reachARR/chloe/commit/0324f19fa79f829834090a219abb0edfe550266d))
* **policy:** 一つのプレースホルダーを複数の宛先の規則で差し替えられるようにする ([69f0a64](https://github.com/f0reachARR/chloe/commit/69f0a6415d1cca73fb66271d0e2f4f37092ad995))
* Rules タブの一覧で、ワークスペースを変えられるかを持ち主ごとに一度だけ尋ねる ([2133477](https://github.com/f0reachARR/chloe/commit/213347783ddd3eddb895f8376b5470cadad1eea7))
* **runner:** 方針を入れ替えたら VM の DNS の許可リストも作り直す ([a7a0443](https://github.com/f0reachARR/chloe/commit/a7a04435bae559214d8b66510bf13c04eadd0d16))
* **secrets:** Basic 認証のユーザー名にする欄のプレースホルダーに、: を書かせない ([00928d3](https://github.com/f0reachARR/chloe/commit/00928d3ff1662480ec1d71d6f5554a570fa898d0))
* **test:** web の確認のポートを、github の確認とぶつからないものにする ([2a4d725](https://github.com/f0reachARR/chloe/commit/2a4d725dab00e82a376e64b87889dbfba38d6aab))
* **web:** 作業中の印をセッションの ID ではなくツールごとの数で出す ([b92df1e](https://github.com/f0reachARR/chloe/commit/b92df1e67c09f974c04e04e80e519e715511bb30))
* **web:** 保存の途中に閉じようとしたら、保存が終わったところで閉じ、保存した規則をすぐに変更なしとして扱う ([63c2344](https://github.com/f0reachARR/chloe/commit/63c234468f152010f3907ad85478d12d5d815164))
* **web:** 尋ねているあいだに保存が終われば、保存していない変更を捨てるかを尋ねるのをやめる ([d39abd4](https://github.com/f0reachARR/chloe/commit/d39abd4d035909d314083cb31e9ec54b0f551ff7))
* **web:** 端末から消したあとに移る一覧へ、端末の検索パラメーターを持ち越さない ([821466e](https://github.com/f0reachARR/chloe/commit/821466eac5ad072a5c8c3d7f376eacaa1a7a7dbc))
