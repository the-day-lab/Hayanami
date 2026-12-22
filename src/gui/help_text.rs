//! ヘルプの本文（日本語と英語。片方を直すときは、もう片方も直す）

use hayanami::tr;

pub fn usage() -> &'static str {
    tr!(USAGE_JA, USAGE_EN)
}

pub fn features() -> &'static str {
    tr!(FEATURES_JA, FEATURES_EN)
}

pub fn version() -> &'static str {
    tr!(VERSION_JA, VERSION_EN)
}

/// 「使い方」タブ
const USAGE_JA: &str = concat!(
    "\n",
    "【1. 基本的な使い方】\n",
    "・メニュー「ファイル → ファイルを開く」からデータファイルを読み込みます。\n",
    "・または、グラフエリアにファイルをドラッグ＆ドロップしてください。\n",
    "・前に開いたファイル・フォルダ・レイアウトは「ファイル → 最近使ったファイル」から開けます（10 件）。\n",
    "・フォルダをドロップすると、フォルダ内（2階層下まで）のデータファイルをまとめて読み込みます。\n",
    "・ZIPファイルをそのまま渡すと、自動的に解凍してパースします\n",
    "  （ZIP内のフォルダも2階層下まで探索します）。\n",
    "・gzip で圧縮したファイル（例：data.csv.gz）も、そのまま渡せば解凍して読み込みます。\n",
    "・Excel のファイル（.xlsx・.xlsm）は、シートごとに 1 つのデータとして読み込みます\n",
    "  （式は計算済みの値を使います。日付の書式のセルは日時として読みます。古い .xls は読めません）。\n",
    "・名前の末尾の「_数字」を除いて同じファイルは、1つのデータにつなぎます。\n",
    "  同じファイル名が複数のフォルダにあるときは、フォルダごとに分けます。\n",
    "・対応フォーマット：CSV（カンマ区切り）、TSV（タブ区切り）\n",
    "  （詳細は「特徴」タブの【対応ファイル形式】を参照してください）\n",
    "\n",
    "【2. グラフの操作】\n",
    "・画面は左から「列一覧」「操作パネル」「グラフ」の順に並びます。\n",
    "  パネルの項目やボタンにマウスを乗せると、短い説明が出ます。\n",
    "・置いた列の数だけグラフが並び、ほかのグラフへ重ねることもできます。グラフの数と、\n",
    "  1 つのグラフに入れる列の数は、どちらも「表示設定」で上限を決めます（既定 50、最大 50）。\n",
    "\n",
    "◆ 列一覧（いちばん左）\n",
    "・読み込んだデータの列が表で並びます。「ソース」で 1 つのデータだけに絞れます\n",
    "  （「すべて」で全部）。「絞り込み」に文字を入れると、その文字を含む列だけを出します。\n",
    "・表の「重複」は重ねたグループの番号（重1 など）、「表示」は描いているグラフの番号です。\n",
    "  絞り込みで隠れた列を描いているときは、表の下に「一覧の外で表示中：N 列」と出ます。\n",
    "・行をダブルクリックすると、選んでいるグラフ（複数ならそれぞれ）へ重ねて置きます。\n",
    "  グラフを選んでいなければ、新しいグラフ（空のグラフがあればそこ）に置きます。\n",
    "・行をグラフ領域へドラッグすると、離した場所に置けます。\n",
    "　－ グラフの中央（青い枠）：そのグラフへ重ねます（空のグラフならそこに置きます）。\n",
    "　－ グラフの上下の端（青い線）：その位置に新しいグラフを差し込みます。\n",
    "　－ 列の左右の端（青い帯）：そのすぐ左・右に新しい列を作って置きます。\n",
    "  ドラッグ中に Esc を押すと取りやめます。\n",
    "・行を右クリックすると、次の操作が選べます。\n",
    "　－ 新しいグラフに置く／選んでいるグラフに置く\n",
    "　－ 表示中のグラフを選ぶ：その列を描いているグラフをまとめて選びます。\n",
    "　－ 名前を変える：足した演算列（近似線の列も）の名前を変えます。その列を使う\n",
    "　　 ほかの演算列の式も、新しい名前に書き換わります。元のファイルの列は変えられません。\n",
    "　－ 単位を付ける：列に単位（mV、℃ など）を付けます。凡例・縦軸の目盛りの上・数値の吹き出し・\n",
    "　　 統計に出て、レイアウトの保存にも残ります。空にすると外れます。窓には、列名から思いつく\n",
    "　　 単位・ほかの列で使った単位・よく使う単位が候補として並び、押すと入ります。\n",
    "　－ グラフN から外す\n",
    "・右上の「◀」で列一覧を畳むと、「▶」と縦書きの「列一覧」だけの細い帯になります\n",
    "  （メニュー「表示 → 列一覧を閉じる／開く」でも同じ）。\n",
    "\n",
    "◆ グラフを選ぶ\n",
    "・グラフをクリックすると橙色の枠が付き、そのグラフだけが選ばれます。\n",
    "  Ctrl を押しながらクリックすると、選ぶグラフを足したり外したりできます。\n",
    "・Esc（どの状態でも）か、列一覧の空いた所のクリックで選択を外します。\n",
    "・操作パネルの見出しに「グラフN の設定」と列名が出て、パネルの入力欄は\n",
    "  選んでいるグラフだけに効きます。複数選んでいるときは最後に選んだグラフの値を出し、\n",
    "  変えた欄は選んでいる全部のグラフに入ります。\n",
    "・各欄の右の「ALL」で、その値を全部のグラフに写します。「クリア」で全部のグラフの\n",
    "  入力を消します。\n",
    "\n",
    "◆ 操作パネルの入力欄（選んでいるグラフに効く）\n",
    "・「しきい値」は上限・下限の2つに分かれており、それぞれ独立して数値を入力できます。\n",
    "  上限を超えた区間・下限を下回った区間はどちらも赤色で強調表示され、赤い点線の\n",
    "  水平線（しきい値ライン）も表示されます。両方入力すると「値の範囲（バンド）」からの\n",
    "  逸脱を検知できます（空欄に戻すとそれぞれ解除されます）。\n",
    "・しきい値を設定したグラフでは、「＜超過」「超過＞」ボタン（またはグラフクリック後に\n",
    "  Ctrl+←→キー）で、画面外にある超過区間へ表示位置をジャンプできます。対象は\n",
    "  マウスが乗っているグラフ、なければ選んでいるグラフです。\n",
    "・選んでいるグラフの右下には、データ全体でしきい値を超えた回数と、超えていた時間の合計が出ます。\n",
    "・「Y軸範囲」（最大・最小）に数値を入力すると、そのグラフのY軸の上端・下端が\n",
    "  指定した値に固定されます。片方だけでも有効で、空欄の側は自動調整のままです\n",
    "  （指定した値が自動の範囲の外にあるときは、自動の範囲と同じ幅で表示します）。\n",
    "  重ね合わせ表示中でも、自動調整より指定した値が優先されます。\n",
    "・Y軸の範囲より外の値は描きません（線は上端・下端で切れます）。\n",
    "・「移動平均」に区間数（2以上の整数）を入力すると、その区間幅で計算した\n",
    "  移動平均線が黒い線として重ねて表示されます（空欄に戻すと解除されます）。\n",
    "・「X軸目盛」「Y軸目盛」で、点線グリッドの本数を「自動」か 1〜10 で変更できます。\n",
    "  「自動」はグラフの大きさに合わせて本数を決め、きりのいい値（90、95、100 など）や\n",
    "  時刻（10分ごとなど）の位置に線を引きます。数字を選ぶと、軸を等分します。\n",
    "・「間引き」をチェックして数 N（2 以上）を入れると、N 点ごとに 1 点だけを使います。\n",
    "  表示・ツールチップ・範囲の統計と、CSV/TSV の「表示中グラフのみ」の出力が間引いた値に\n",
    "  なります。重ねた線は、重ね先のグラフの指定に従います。\n",
    "・「重複スケール」で、重ねた線の縮尺を選べます（重ねたグループごとに持ちます）。\n",
    "　－ 絶対値統一（元の線と同じ軸）：元の線と同じ軸目盛りのまま重ねます。\n",
    "　－ 実数値共有：重ねた線だけ右側に専用の軸目盛りを表示します。\n",
    "　－ 正規化：各波形を0〜100%の範囲に変換して重ね、形の変化だけを比較できます。\n",
    "\n",
    "◆ 凡例・重ね\n",
    "・グラフの上には線の名前が「G1 ソース1 列名」の形で、線と同じ色の印つきで並びます。\n",
    "  グラフの色を単色にしていても、重ねた線は見分けられるように別の色になります。\n",
    "  名前が省略されているときは、マウスを乗せると全文（ファイル名つき）を表示します。\n",
    "・重ねたグラフの左上には「重1」のようにグループの番号が付きます（列一覧の「重複」と同じ番号）。\n",
    "・凡例を右クリックすると「… を外す」で、その線をグラフから外せます。外した線に\n",
    "  重ねていた線があれば、そのうち最初の線がグラフを引き継ぎます。\n",
    "  線を全部外すと、空のグラフが 1 つ残ります。\n",
    "\n",
    "◆ 並べ替え・高さ・列\n",
    "・グラフとグラフの境目（区切り線）を左ドラッグすると、上下のグラフの高さ配分を\n",
    "  自由に変更できます。「グラフ高さリセット」で選んでいるグラフを、「ALL」で全部を\n",
    "  均等な配分に戻せます。\n",
    "・グラフ左上のつまみ（点が並んだ印）を上下にドラッグすると、グラフの順番を\n",
    "  入れ替えられます。行の中央（青い枠が出る位置）に落とすと、そのグラフへ重ねて\n",
    "  1つにまとめられます（Escで取り消し）。\n",
    "  重ねた線の凡例（G2 など）をドラッグして境目や列の右端で離すと、好きな位置へ\n",
    "  分けて戻せます。別のグラフの中央で離すと、重ね先が移ります。\n",
    "  列の右端（青い帯が出る位置）に落とすと、そのグラフがすぐ右の新しい列に移ります。\n",
    "  列と列の間にも入れられます（列は最大10。空いた列は詰まります）。メニュー\n",
    "  「表示 → 1列に戻す」で、すべてのグラフを1列にまとめられます。\n",
    "・よく使う操作は、メニューの「操作」と「表示」からも実行できます。\n",
    "・操作パネル右上の「◀」（または Ctrl+B）で操作パネルを閉じると、グラフが広く表示され、\n",
    "  細い操作列（縮尺・高さのリセット、散布図などの別窓、BMP保存、コピー）だけが残ります。\n",
    "  「▶」（または Ctrl+B）で元に戻ります。列一覧と両方畳むと、細い帯が 2 本並びます。\n",
    "\n",
    "【3. ズーム・パン】\n",
    "・マウスホイール: グラフをカーソル位置を中心にズームイン／アウト\n",
    "・左ドラッグ: グラフを左右にスクロール（パン）\n",
    "・「横軸ズーム同期」: 有効時、1つのグラフをズームすると全グラフが同じ倍率で連動します。\n",
    "・「時間スケール同期」: チェックした瞬間、一番上のグラフの表示幅（1目盛りあたりの時間）に他の全グラフが自動で揃います（各グラフの中心時刻はそのまま）。以降もいずれかのグラフをズームすると、そのスパンが全グラフにコピーされ続けます。開始日時がファイルごとに大きく異なるデータ同士でも、目盛り間隔を揃えて波形の形を比較したい場合に使用してください。有効な間は「横軸ズーム同期」は使用できません。\n",
    "・「パン同期」: 有効時、1つのグラフをドラッグすると全グラフが同じ移動量で連動します。\n",
    "・「日時同期」: チェックした瞬間、一番上のグラフの日時範囲に他の全グラフが自動で揃います。以降もいずれかのグラフをズーム・パンすると、その絶対的な日時範囲が全グラフにそのままコピーされます。開始日時がファイルごとに大きく異なるデータ同士を、同じ日時で揃えて見たい場合に使用してください。有効な間は「横軸ズーム同期」「時間スケール同期」「パン同期」は使用できません。元に戻すには「スケールリセット」ボタンを使用してください。\n",
    "・「スケールリセット」ボタン: 選んでいるグラフの表示範囲をデータ全体に戻します。\n",
    "  右の「ALL」で全グラフを戻します。\n",
    "・グラフ上を一度クリックすると、キーボードでも操作できるようになります。\n",
    "  ←→キー: 左右にスクロール（パン） / +－キー: ズームイン・アウト\n",
    "  （Shift併用で細かい刻み幅） / Homeキー: スケールリセットと同じく全体表示に戻す\n",
    "  Ctrl+←→キー: 次/前のしきい値超過区間へジャンプ（「超過区間ジャンプ」ボタンと同じ）\n",
    "  Alt+←→キー（マウスの戻る・進むボタン）: 拡大・移動の前の表示範囲へ戻る／進む\n",
    "  Ctrl+Z / Ctrl+Y : グラフへの列の配置・並べ替え・重ね・入力欄・目印の変更を取り消す／やり直す\n",
    "                    （表示範囲は Alt+← で戻します。データを読み込むと、それより前には戻れません）\n",
    "\n",
    "【4. ツールチップ・クロスヘア】\n",
    "・グラフエリアにマウスを乗せると、全グラフを貫く垂直のガイド線が表示されます。\n",
    "・ツールチップには、カーソル位置の時刻と各グラフのデータ値が表示されます。\n",
    "・グラフ上で中クリック（ホイールクリック）すると、その位置に青い破線の基準点\n",
    "  （デュアルカーソル）を固定できます。固定中はツールチップに基準点からの\n",
    "  経過時間(ΔT)と、各グラフの基準点位置からの値の差(ΔY)が追加表示されます。\n",
    "  もう一度中クリックすると解除されます。基準点はパン・ズームしても同じ時刻を\n",
    "  指し続けます。\n",
    "\n",
    "【5. グラフ選択範囲の統計情報】\n",
    "・グラフ上で右クリックしながらドラッグすると、青い点線の矩形で範囲を選択できます。\n",
    "・ボタンを離すと、選択範囲内のデータについて以下をダイアログ表示します。\n",
    "　－ 開始点・終了点の日時\n",
    "　－ 件数・最大値・最小値・平均値・中央値・標準偏差\n",
    "　－ 実効値(RMS)・ピーク間（最大−最小）・周波数と周期（平均値を上向きにまたぐ間隔から。\n",
    "　　またぐのが 2 回未満なら出ません。行番号のデータは 回/行・行）\n",
    "　－ 変化量（開始点→終了点の値の差）と、秒／分／時あたりの変化量\n",
    "　－ 近似直線（最小二乗法）の傾き・切片・決定係数(R^2)、および\n",
    "　　近似直線から算出した変化量・秒／分／時あたりの変化量\n",
    "・ダイアログを閉じる（OK）まで選択範囲の矩形は表示されたままになり、\n",
    "　その間にマウスホイールを操作してもグラフは動きません。\n",
    "・ダイアログには以下のボタンがあります。\n",
    "　－ 「統計をコピー」：表示中の統計文言をテキストとしてクリップボードへ\n",
    "　　コピーします。\n",
    "　－ 「生データもコピー」：統計文言に加え、選択範囲内の時刻・値をタブ区切り\n",
    "　　テキストでコピーします（Excel等にそのまま貼り付け可能）。\n",
    "　－ 「画像をコピー」：統計ダイアログ自体の見た目を画像としてクリップボードへ\n",
    "　　コピーします。\n",
    "　－ 「区間Aとして記録」：選択範囲を区間Aとして記憶します。続けて別の範囲を\n",
    "　　選択して「区間Bとして記録・比較」を押すと、区間A・区間Bの統計を並べて\n",
    "　　比較表示します（平均・最大・最小などの差分・変化率も算出されます）。\n",
    "\n",
    "【6. データ整理・データクリア】\n",
    "・「データ整理」ボタン: 読み込み済みのデータを一覧から選び、結合や削除ができます。\n",
    "  「↑ 上へ」「↓ 下へ」で、選んだデータの並びを変えられます（ソース欄の選択肢の順になります）。\n",
    "  「読み込み設定」で、選んだ 1 件の見出し行（自動・なし・行番号）と、何行目から何行目まで・何列目から何列目まで読むか、横軸を日付にするか行番号にするかを決めて\n",
    "  読み込み直せます（ファイルの先頭を見ながら、行をクリックして見出しにできます）。ドロップしたときは自動のままです。\n",
    "・「データクリア」ボタン: 読み込んだデータをすべて消去し、初期状態に戻します。\n",
    "\n",
    "【7. 表示設定】\n",
    "・「値がない所で線を切る」: 空欄や数値でない値の所で、線を途切れさせます（既定はオフで、\n",
    "  前後の点をつなぎます）。表示範囲が広いと、短い欠けは見えないことがあります。\n",
    "・「表示設定」ボタン: グラフの色（グラフ別配色／色1〜色10の単色）と、X軸に表示する時刻の書式\n",
    "  （プリセットまたは自由入力）をまとめて設定できます。\n",
    "  自由入力では %H=時、%M=分、%S=秒、%f=ミリ秒（3 桁）が使えます。\n",
    "・X軸の表示形式の「自動」（既定）は、グラフの幅と表示期間に合わせて、時刻の\n",
    "  書式と目盛りの本数を変えます（左パネルの「X軸目盛」で数字を選ぶと上限になります）。\n",
    "  拡大して区切りが 1 秒より細かくなると、ミリ秒まで表示します。\n",
    "・同じ画面、またはメニュー「表示 → テーマ」で、Windowsに合わせる（既定）／ライト／ダーク を選べます。\n",
    "・「グラフの数の上限」で、グラフの枠の数と、1 つのグラフに入れる列の数の上限を\n",
    "  それぞれ 1〜50 で決めます（既定は 50。多すぎるとメモリが足りなくなるのを防ぐため）。\n",
    "\n",
    "【8. 散布図（XY相関分析）】\n",
    "・「散布図」ボタン: 任意の2列（ファイル・系列をまたいでも可）をX軸・Y軸に選び、\n",
    "  相関関係を点の散らばりとして確認できるモードレスの別窓を開きます。\n",
    "・「表示中の区間のみ（メイン画面のズーム範囲に連動）」チェックをONにすると、\n",
    "  現在表示中の先頭グラフの表示区間（時間範囲）に対象データを絞り込み、\n",
    "  ズーム・パンにも自動追従します。OFFの場合（既定）はX軸の列が属する\n",
    "  ソースのデータ全域が対象です（ヒストグラム・FFTと同じ仕組み）。\n",
    "・実際に集計された時間範囲（開始〜終了時刻）が画面上に明記されます。\n",
    "・点数・相関係数(r)・決定係数(R^2)・最小二乗法による近似直線を自動計算し、\n",
    "  赤い近似直線として重ねて表示します。\n",
    "・「見せ方」で、3 列以上の表し方を選べます。\n",
    "　－ 3列目を色で：点の色が 3 列目の値（小さいと青、大きいと赤）になります。\n",
    "　－ Yを重ねる：同じ X に Y を 4 本まで重ねます。大きさが違うときは「列ごとの範囲にそろえる」。\n",
    "　－ 総当たり：5 列までの全部の組み合わせを並べ、相関係数(r)を添えます。\n",
    "　－ 3D：高さ方向は Z（「高さ:」で Y に変更可）。左ドラッグで回転、ホイールで拡大、ダブルクリックで元に戻ります。\n",
    "　　「向き」で正面・上・横から見られます。点の色は Z の値です。\n",
    "　　近似直線と相関の式は「2列」のときだけ出します。\n",
    "・「点を線でつなぐ」をオンにすると、点を時刻の順に線でつなぎます。\n",
    "・グラフの上でホイールを回すと拡大・縮小、左ドラッグで移動します。「ズーム:」で\n",
    "  両方／X軸のみ／Y軸のみ を選べます。軸の数字の上で回すと、その軸だけ拡大します。\n",
    "  「ズーム解除」かダブルクリックで全体に戻ります。CSV/TSV の保存は全部の点です。\n",
    "・散布図ウィンドウを開いたままでも、メイン画面のグラフ操作（ズーム・パン等）を\n",
    "  続けられます（軸の列を選び直すと再描画されます）。\n",
    "・「目盛り線」チェックボックスと本数コンボで、点線グリッドのON/OFFと本数\n",
    "  （「自動」か 1〜10）を変更できます。「色...」ボタンで目盛り線の色も変更できます。\n",
    "・データの集計中は画面下部のステータスバーに「集計中... 経過 X秒」と表示され、\n",
    "  完了すると「準備完了　点数: N件」に切り替わります。\n",
    "・「CSV保存」「TSV保存」ボタンで、表示中の全データ点（X値・Y値）を表形式で\n",
    "  デスクトップへ保存できます。「BMP保存」「クリップボード転送」で、この\n",
    "  ウィンドウの表示内容を画像として保存・コピーすることもできます。\n",
    "\n",
    "【9. ヒストグラム（度数分布）】\n",
    "・「ヒストグラム」ボタン: 任意のソース・列を1つ選び、値の分布を棒グラフで\n",
    "  確認できるモードレスの別窓を開きます。\n",
    "・区分は「個数」か「幅」で指定します。個数（ビン数）はスタージェスの公式で自動計算され、\n",
    "  入力欄で上書きできます（空欄・0以下・非数値を入力した間は直前の有効値を維持します）。\n",
    "  「幅」では 1 区分の幅を指定します（区分は 500 まで）。\n",
    "・「横軸の範囲（値）」の下限・上限で、左端と右端の値を指定できます\n",
    "  （空欄はデータに合わせます）。範囲の外の値は\n",
    "  数えず、件数を「範囲外」に出します。平均と標準偏差は、数えた値で求めます。\n",
    "・「表示中の区間のみ（メイン画面のズーム範囲に連動）」チェックをONにすると、\n",
    "  メイン画面の先頭グラフの表示区間に集計対象を絞り込み、ズーム・パンにも\n",
    "  自動追従します。OFFの場合はデータ全域が対象です。\n",
    "・実際に集計された時間範囲（開始〜終了時刻）が画面上に明記されます。\n",
    "・「目盛り線」チェックボックスと本数コンボで、点線グリッドのON/OFFと本数\n",
    "  （「自動」か 1〜10）を変更できます。「色...」ボタンで目盛り線の色も変更できます。\n",
    "・件数・ビン数・平均・標準偏差が情報ラベルに表示されます。\n",
    "・「CSV保存」「TSV保存」ボタンで、各ビンの範囲（下限・上限）と度数を表形式で\n",
    "  デスクトップへ保存できます。「BMP保存」「クリップボード転送」で、この\n",
    "  ウィンドウの表示内容を画像として保存・コピーすることもできます。\n",
    "\n",
    "【10. FFT（周波数解析）】\n",
    "・「FFT」ボタン: 任意のソース・列を1つ選び、周波数スペクトルを折れ線グラフで\n",
    "  確認できるモードレスの別窓を開きます。\n",
    "・窓関数は「矩形(生データ)」「ハニング」「ハミング」「三角」「ブラックマン」\n",
    "  「ブラックマン・ハリス」「フラットトップ」の7種類から選べます（選択肢にマウスを\n",
    "  乗せると、それぞれの特徴が出ます）。\n",
    "・「表示中の区間のみ（メイン画面のズーム範囲に連動）」チェックで、ヒストグラム\n",
    "  と同じくメイン画面の表示区間への絞り込み・自動追従を切り替えられます。\n",
    "・マウスホイールで周波数軸をズーム、左ドラッグでパンできます。「ズーム解除」\n",
    "  ボタンで全域表示に戻せます。グラフにマウスを乗せると、その位置の周波数・\n",
    "  振幅をツールチップで確認できます。\n",
    "・目盛り線（ON/OFF・本数・色）も散布図・ヒストグラムと同じ設定ができます。\n",
    "・サンプリング周波数・FFT点数(N)・スペクトル点数が画面上に表示されます。\n",
    "・「CSV保存」「TSV保存」ボタンで、周波数と振幅の一覧を表形式でデスクトップへ\n",
    "  保存できます。「BMP保存」「クリップボード転送」で、このウィンドウの\n",
    "  表示内容を画像として保存・コピーすることもできます。\n",
    "\n",
    "【11. ファイル保存】\n",
    "・メニュー「ファイル → BMP形式で保存」でグラフエリアをBMPとして保存できます。\n",
    "  「PNG形式で保存」や「PNG」ボタンでは、PNGで保存できます（BMPより小さい）。\n",
    "・操作パネルの「BMP」ボタンでも同様に保存できます。\n",
    "・メニュー「ファイル → PDF形式で保存」でグラフエリアをPDF（画像埋め込みの\n",
    "  単一ページ）として保存できます。\n",
    "・「クリップボード転送」ボタンを押すと、グラフ画像をそのままクリップボードへ\n",
    "  コピーできます。他のアプリ（Word・PowerPoint・メールなど）へそのまま\n",
    "  貼り付けたい場合に使用してください。\n",
    "・メニュー「ファイル → CSV形式で保存／TSV形式で保存」で、データを表形式の\n",
    "  テキストファイルとして書き出せます（CSVはカンマ区切り、TSVはタブ区切り）。\n",
    "  それぞれ以下の3種類から選べます。\n",
    "　－ すべて保存：読み込み済みの全データ（全ソース・全列）を、期間を絞らずに出力します。\n",
    "　－ 表示中の時間軸区間ですべて：全ソース・全列を、先頭のグラフに表示中のX軸範囲で\n",
    "　　絞り込んで出力します。\n",
    "　－ 表示中グラフのみ：今画面に表示している各グラフだけを（間引きの指定があれば間引いて）、\n",
    "　　それぞれの表示中X軸範囲で絞り込んで出力します。\n",
    "・操作パネルの「CSV」「TSV」ボタンでも、上記の\n",
    "  「表示中グラフのみ」と同じ内容をワンクリックで保存できます。\n",
    "・1列目が時刻、2列目以降が各ソース（またはグラフ）の値です。同じ時刻の\n",
    "  データがあれば同じ行にまとめ、無い場合はその欄を空欄にします。\n",
    "・出力中はステータスバーに進捗率（%）が表示されます。\n",
    "\n",
    "【12. ステータスバー】\n",
    "・画面下部に読み込みの進捗状況が表示されます。\n",
    "・読み込み中は「読み込み中... (N件) 経過 M秒」のように件数と経過時間を表示します。\n",
    "・ZIPファイルを展開している間は「ZIP展開中... (N件) 経過 M秒」と表示されます。\n",
    "・1件読み込みが完了すると、ファイル名と読み込みに掛かった時間を表示します\n",
    "  （他のファイルがまだ読み込み中の場合は残り件数も併記されます）。\n",
    "・CSV/TSV形式でのデータ出力中は「CSV/TSV出力中... N%」のように進捗率が\n",
    "  表示されます。\n",
    "\n",
    "【13. 読み込み直し・貼り付け】\n",
    "・F5（ファイル → 読み込み直し）で、同じファイルを読み直します。グラフの配置、\n",
    "  表示範囲、しきい値、時間ずらし、演算列はそのままです。\n",
    "・「ファイル → 追記を自動で読み込み直す」をオンにすると、2 秒ごとにファイルを調べ、\n",
    "  書き足されていれば読み直します。末尾を表示しているグラフは、増えた分だけ表示が進みます。\n",
    "  この指定は保存しません。\n",
    "・Excel などで表を（見出し行ごと）コピーして Ctrl+V を押すと、そのまま読み込めます。\n",
    "  入力欄に文字を入れている間は、通常の貼り付けになります。\n",
    "\n",
    "【14. 時間ずらし・演算列】\n",
    "・「操作 → 時間ずらし」で、データごとに時刻を秒単位でずらせます（行番号のデータは行数）。\n",
    "  「先頭をそろえる」は、全部の先頭を一覧のいちばん上のデータに合わせます。\n",
    "  重ねて比べるときは「日時同期」をオンにしてください。\n",
    "  「時差で入力」は、データの時差と表示したい時差を選んで「時差を反映」を押すと、\n",
    "  ずらす量が入ります（夏時間は自動では判定しないので、該当する方を選びます）。\n",
    "  「波形の形で合わせる」は、基準と合わせる側の列を選んで「ずれを求めて欄へ入れる」を押すと、\n",
    "  形がいちばん重なるずれ（相互相関）を求めて欄に入れます。相関が 1 に近いほど確かです。\n",
    "・「操作 → 演算列の追加」で、列を計算して新しい列を作ります。列は [列名] で指定します。\n",
    "  + - * / ^ ( ) と abs sqrt log10 ln exp diff（1 秒あたりの変化量）integ（時間で積分）\n",
    "  cumsum（上の行からの合計）lpf・hpf（x, 遮断周波数 Hz の 1 次ローパス・ハイパス）\n",
    "  bpf（x, 低い方の Hz, 高い方の Hz のバンドパス）movrms（x, 秒：直前の幅の実効値）min max（2 つの値）\n",
    "  clamp（x, 下限, 上限）fit（x, 次数 1〜6 の多項式で近似）fitexp fitlog fitpow（指数・対数・\n",
    "  累乗で近似。x は最初の行からの経過秒。後ろに「始まり, 終わり」の秒を足すと、その区間だけで\n",
    "  近似し、外の行は値なし。例: fit([温度], 2, 60, 300)）が使えます。\n",
    "  比較 > < >= <= == != は成り立てば 1、違えば 0 になり、and（&&）or（||）not(x) で組み合わせ、\n",
    "  if(条件, 成り立つとき, 成り立たないとき) で値を選べます。比較は + - より後に計算します。\n",
    "  例: if([温度] > 80 and [圧力] < 1, 1, 0)\n",
    "  例: [V]*0.001+5（係数とオフセット）、[V]*[I]、diff([位置])、sqrt([ax]^2+[ay]^2)、\n",
    "  integ([流量])、lpf([V], 10)\n",
    "  別のデータの列どうしは計算できません。\n",
    "・グラフを右クリックして「近似線を重ねる」で、直線・多項式（2〜6 次）・指数・対数・累乗の\n",
    "  近似線を重ねます。式と決定係数（R^2）はグラフの左下に出ます。範囲は「データ全体」か\n",
    "  「表示中の範囲」。窓を開いたままグラフを拡大・移動でき、「表示中の範囲」なら見ている\n",
    "  区間で引き直します（立ち上がりを除く、区間ごとの傾きを比べる、などに使います）。\n",
    "  「列として追加」で同じ近似を演算列（fit など）にできます（表示中の範囲なら範囲付き）。\n",
    "  列の名前は「列名_種類」（表示中の範囲なら後ろに時刻の範囲）が入り、書き換えられます。\n",
    "\n",
    "【15. 表示範囲の指定・目印・レイアウト・対数軸】\n",
    "・「表示 → 表示範囲の指定」（Ctrl+G）で、開始と終了の日時を入力して移動できます。\n",
    "  「開始へ移動」は、今の表示幅のまま開始の日時を中央にします。\n",
    "・グラフを指して M キーを押すと、その時刻に目印（青い点線）を付けます。\n",
    "  「操作 → 目印の一覧」で、メモの入力、移動、削除（すべて削除も）ができます。\n",
    "  画像の保存にも残ります。消しすぎたときは、一覧を閉じて Ctrl+Z で戻せます。\n",
    "  データクリアで目印も消えます。\n",
    "・「表示 → ビューを追加」で、グラフの並びを別に持つタブを作れます（タブが 2 つ以上のとき、\n",
    "  グラフの上にタブが出ます）。同じデータを別の組み合わせで見比べるときに使います。\n",
    "  タブを右クリックすると閉じられます。レイアウトの保存は、今のタブの並びだけを保存します。\n",
    "・「操作 → 条件で探す」（グラフの右クリックからも開けます）で、列の値が指定より\n",
    "  大きい（小さい）区間を一覧にできます。右クリックで開くと、そのグラフの列と\n",
    "  しきい値が初めから入ります。短い区間は「最短の長さ」で除けます。\n",
    "  見つけた区間はグラフに青い帯で出ます（チェックを外すと消えます）。\n",
    "  この窓を開いたままグラフを拡大・移動できます。「移動」でその区間を表示し、\n",
    "  「目印にする／目印を外す」で 1 件ずつ、「すべて目印にする／すべて外す」でまとめて、\n",
    "  区間の始まりに条件をメモした目印を付け外しします。\n",
    "・「ファイル → レイアウトを保存」で、グラフの並び・列の選択・しきい値・Y 範囲・同期・\n",
    "  目印・演算列をファイル（.hylayout）に保存します。「レイアウトを読み込む」を選ぶと、\n",
    "  同じファイル名（なければ同じ列名）を選び直します。データより先に読み込んでもよく、\n",
    "  その線は同じ名前のファイルを読み込んだときに表示されます。\n",
    "  .hylayout は、データと一緒にドロップしたり exe に渡したりしても読み込めます。\n",
    "・「表示 → Y軸を対数にする」で、グラフごとに対数の目盛りにできます。0 以下の値は\n",
    "  下端の外になります。「実数値共有」「正規化」で重ねた線の右の軸は対数になりません。\n",
    "・FFT の窓の「dB 表示」で、振幅を dB（振幅 1 が 0 dB、表示は最大から 100 dB 下まで）にします。\n",
    "・FFT の窓の「スペクトログラム」で、区間を短く区切って FFT し、時間ごとの周波数の強さを\n",
    "  色で出します（横が時間、縦が周波数、赤いほど強い。色は最大から 80 dB 下まで）。\n",
    "  回転数が上がっていく音や振動など、周波数が時間で変わる様子を見るときに使います。\n",
    "  チェックを入れたとき窓が「矩形」なら「ハニング」に切り替えます（漏れで背景がにじむため）。\n",
    "  CSV/TSV の保存は、振幅のままです。\n",
    "\n",
    "【16. 右クリックメニュー・XY 表示】\n",
    "・グラフの上でドラッグせずに右クリックすると、目印の追加、Y 軸の対数、横軸の選択、\n",
    "  全体表示、表示範囲の指定、PNG 保存のメニューが出ます（右ドラッグは範囲の統計）。\n",
    "  「グラフN のヒストグラム／散布図／FFT」で、そのグラフの列を選んだ状態の窓を開きます。\n",
    "  散布図は、重ねたグラフなら先の 2 本、XY 表示ならその横軸と縦軸が入ります。\n",
    "・「横軸」で時刻の代わりに同じデータの列を選ぶと、XY 表示（点の散布）になります。\n",
    "  打つのは表示範囲の時間帯の点です。「日時同期」をオンにすると、他のグラフの拡大・移動に\n",
    "  合わせて時間帯が変わります。横軸の範囲は列全体で固定です。\n",
    "  XY 表示の上では、拡大・移動・目印・範囲の統計はできません。移動平均と差分は描きません。\n",
    "  CSV/TSV の保存は、時刻と縦軸の列です。重ね表示中のグラフでは選べません。\n",
    "・「すべてのグラフの横軸」（右クリックか「表示」メニュー）で、まとめて切り替えられます。\n",
    "  列は名前で対応づけ、同じ名前の列がないグラフは変えません。グラフごとの指定もできます。\n",
    "・「点を線でつなぐ」で、XY 表示の点を時刻の順に線でつなぎます。点が多すぎて線に\n",
    "  できないときは点のまま表示し、見出しに書き添えます。\n",
);

/// 「特徴」タブ
const FEATURES_JA: &str = concat!(
    "\n",
    "【特徴】\n",
    "・最大 32個 のデータファイル（グループ）をまとめて読み込めます\n",
    "  （メモリ使用量を抑えるため、内部では1件ずつ順番に処理されます）。\n",
    "・たくさんのグラフ（既定で最大 50 個。表示設定で変更）を並べて、それぞれ別のソース・別の列を表示できます。\n",
    "・フォルダ／ZIPファイルをドロップすると、中のデータファイルを2階層下まで探索して読み込みます。\n",
    "・マウスホイールでズーム、ドラッグで左右スクロール（パン）ができ、複数グラフを連動させることも可能です。\n",
    "・グラフ上を右クリックドラッグで囲むと、範囲内の統計情報（最大・最小・平均・中央値・\n",
    "  標準偏差・変化量・近似直線）を確認できます。\n",
    "・表示中のグラフ領域をBMP画像として保存、またはクリップボードへコピーできます。\n",
    "・データをCSV／TSV形式で書き出せます（すべて保存／表示中の時間軸区間ですべて／\n",
    "  表示中グラフのみ、の3種類から選択可能）。\n",
    "・グラフの目盛り線（点線グリッド）の本数をX軸／Y軸それぞれ「自動」か1〜10で変更できます。\n",
    "・左の列一覧から、ダブルクリックかドラッグで列をグラフに置けます。ほかのグラフへ\n",
    "  重ねて表示（絶対値統一／実数値共有／正規化の3モード）することもできます。\n",
    "・グラフをクリックして選ぶと、しきい値などの入力欄がそのグラフだけに効きます\n",
    "  （「ALL」で全グラフへ写せます）。\n",
    "・グラフ間の境界線をドラッグして、各グラフの高さ配分を自由に調整できます\n",
    "  （「グラフ高さリセット」ボタンで均等な配分に戻せます）。\n",
    "・グラフごとに上限／下限のしきい値を独立して設定し、超過区間の色分けとしきい値\n",
    "  ラインの表示、画面外の超過区間へのジャンプ（ボタン／Ctrl+←→キー）ができます。\n",
    "・グラフごとに移動平均線（区間数を指定）を重ねて表示できます。点の間引きもできます。\n",
    "・グラフごとにY軸の表示範囲（最小値・最大値、片方だけの入力も可）を手動で\n",
    "  固定できます。重ね合わせ表示中でも固定した範囲が優先されます。\n",
    "・読み込み済みデータの結合・削除（データ整理）や、全消去（データクリア）が行えます。\n",
    "・選択範囲の統計情報はテキスト・生データ（Excel向けタブ区切り）・画像として\n",
    "  それぞれクリップボードへコピーできます。\n",
    "・2つの選択範囲（区間A・区間B）の統計を記録し、差分・変化率を比較表示できます\n",
    "  （区間比較）。\n",
    "・任意の2列（ファイル・系列をまたいでも可）を軸にとった散布図で相関関係を確認でき、\n",
    "  相関係数(r)・決定係数(R^2)・近似直線を自動計算します（散布図）。散布図の\n",
    "  目盛り線もON/OFF・本数・色を個別に設定できます。\n",
    "・グラフ上を中クリックすると青い破線の基準点（デュアルカーソル）を固定でき、\n",
    "  マウス位置との経過時間(ΔT)・各グラフの値の差(ΔY)をツールチップで確認できます。\n",
    "・任意の1列の値の分布をヒストグラム（度数分布）として確認できます。区分は個数か幅で\n",
    "  指定でき、集計範囲は表示中区間／データ全域を切り替えられます。\n",
    "・任意の1列の周波数スペクトルをFFTで確認できます。窓関数（矩形／ハニング／ハミング／\n",
    "  三角／ブラックマン／ブラックマン・ハリス／フラットトップ）を切り替えられ、周波数軸はズーム・パンにも対応します。\n",
    "・グラフ画像はBMPに加え、PNG、PDF形式（単一ページ・画像埋め込み）でも保存できます。\n",
    "・F5 での読み込み直し（追記の自動読み込みも可）と、Ctrl+V での表の貼り付け読み込み。\n",
    "・時間ずらし、列どうしの計算（演算列）、日時を指定した移動、目印とメモ。\n",
    "・レイアウトの保存・読込、Y 軸の対数表示、FFT の dB 表示。\n",
    "・ステータスバーで読み込みの進捗状況（件数・経過時間・完了時刻）を確認できます。\n",
    "・高DPI（拡大表示）環境に対応し、モニターごとにDPI設定が異なる環境でも自動調整されます。\n",
    "・実行ファイル単体（ダブルクリック）で起動できます。終了時に、テーマ・言語・表示設定・\n",
    "  パネルの開閉・窓の位置などを、同じフォルダの Hayanami.ini に保存します\n",
    "  （削除すると初期設定に戻ります）。\n",
    "\n",
    "【対応ファイル形式】\n",
    "・CSV（拡張子 .csv、カンマ区切り）と TSV（拡張子 .tsv、タブ区切り）。\n",
    "・.csv で、どの行にも同じ数の ; があるものはセミコロン区切りとして読み、\n",
    "　値の中のカンマは小数点とみなします（21,5 は 21.5、1.013,25 は 1013.25）。\n",
    "・左の列から見て、最初の日付の列が横軸になります。\n",
    "　例：2026/01/31、2026-01-31 12:34、2026/01/31 12:34:56.789、2026-01-31T12:34:56\n",
    "　年が最後の日付（31/01/2026、01.31.2026 など）も読みます。日と月のどちらが先かは\n",
    "　13 以上の数の位置で決め、決められないときは「表示設定」の「年が最後の日付の読み方」に従います。\n",
    "・日付の列がなく、見出しが unix・epoch・posix を含む（または timestamp の）数値の列があれば、\n",
    "　UNIX 時刻（秒・ミリ秒・マイクロ秒・ナノ秒は値の大きさで判別）として現地時刻で横軸にします。\n",
    "・日付の列がなければ、横軸は行番号（データの1行目が1）になります。\n",
    "　このとき統計の時間当たりの値は「1行当たり」、FFTの周波数は「回/行」です。\n",
    "　日付のあるデータとは、日時同期・差分・散布図で対応づけられません。\n",
    "・見出し行があれば列名に使います。表の前にある前置きの行は読み飛ばします。\n",
    "・数値でない列（文字の列、2つ目以降の日付の列）は表示対象から除きます。\n",
);

/// 「基本情報」タブ
const VERSION_JA: &str = concat!(
    "\n",
    "Hayanami（波形ビューア）\n",
    "バージョン: ",
    env!("CARGO_PKG_VERSION"),
    "\n",
    "\n",
    "複数のデータファイルの時系列データを、グラフとして並べて見比べるための\n",
    "Windows用ビューアーです。\n",
    "「2つのデータの波形を重ねて比べたい」「同じファイルでも違う列を見比べたい」\n",
    "といった場面で、ファイルをドラッグ＆ドロップするだけで波形グラフを描画できます。\n",
    "\n",
    "開発環境: Rust / egui（eframe）\n",
    "コンパイラ: rustc（GNU ツールチェイン）\n",
    "\n",
    "※免責事項※\n",
    "本ツールの利用により生じた直接的、間接的な損害について、開発者は一切の責任を負いません。\n",
    "解析結果は参考値としてご利用ください。\n",
);

const USAGE_EN: &str = r#"
[1. Basics]
- Load data files from the menu "File > Open file".
- Or drag and drop files onto the graph area.
- Files, folders and layouts opened before are in "File > Recent files" (10 entries).
- Drop a folder to load all data files in it (up to 2 levels deep).
- Pass a ZIP file as it is and it is extracted and parsed automatically
  (folders inside the ZIP are also searched up to 2 levels).
- gzip-compressed files (e.g. data.csv.gz) are also decompressed and loaded.
- Excel files (.xlsx, .xlsm) load each sheet as one data set (formulas use their saved
  values; cells with a date format are read as dates; old .xls files are not supported).
- Files whose names differ only in a trailing "_number" are joined into one data set.
  When the same file name exists in several folders, each folder is kept separate.
- Supported formats: CSV (comma separated), TSV (tab separated)
  (see "Supported file formats" on the Features tab)

[2. Working with graphs]
- From the left: the column list, the side panel and the graphs.
  Hover over items and buttons in the panels to see a short description.
- One graph is added per column you place, and columns can be overlaid on other graphs.
  The number of graphs and of columns per graph are limited in Display Settings (default 50, max 50).

* Column list (far left)
- Lists the columns of the loaded data. "Source" limits it to one data set ("All" for all).
  Type in "Filter" to show only columns whose names contain the text.
- "Ov" shows the overlay group (Ov1 ...), "G#" the graph numbers drawing the column.
  Columns shown in graphs but hidden by the filters are counted below the list.
- Double-click a row to overlay the column onto the selected graph (each one, if several).
  With no graph selected it goes into a new graph (or an empty one).
- Drag a row onto the graph area and drop it:
  * At the center of a graph (blue frame): overlays it there (or fills an empty graph).
  * At the top or bottom edge of a graph (blue line): inserts a new graph there.
  * At the left or right edge of a column (blue band): makes a new column there.
  Esc cancels the drag.
- Right-click a row for "Put on a new graph", "Put on the selected graph",
  "Select the graphs showing it", "Rename...", "Set Unit..." and "Remove from Graph N".
  Rename works on added calculated columns (trend columns too); formulas of other
  calculated columns that use it are updated. Columns from the file cannot be renamed.
  "Set Unit..." gives a column a unit (mV, degC, ...). It shows in the legend, at the
  top of the y axis labels, in the value tooltip and in the statistics, and is saved with
  the layout. Leave it empty to remove it. Suggestions (guessed from the column name,
  units used on other columns, common units) are listed; click one to use it.
- The arrow at the top right folds the column list into a narrow strip with an arrow and
  the word "Columns" (also "View > Close / Open column list").

* Selecting a graph
- Click a graph to select only that graph (orange frame). Ctrl+click adds or removes graphs.
- Esc (at any time) or a click on an empty part of the column list clears the selection.
- The side panel heading shows "Graph N" and the column name, and the fields apply to the
  selected graphs only. With several selected, the last one's values are shown and a
  changed field is set in all of them.
- "ALL" next to a field copies its value to every graph. "Clear" empties it in every graph.

* Fields of the side panel (for the selected graph)
- "Limit" has an upper and a lower field, used independently.
  Ranges above the upper or below the lower limit turn red, and red dotted
  threshold lines are drawn. Fill both to detect values leaving a band
  (empty a field to disable it).
- With thresholds set, "< Prev" and "Next >" (or Ctrl+Left/Right after clicking a graph)
  jump to violations outside the view. The target is the graph under the mouse, or else
  the selected graph.
- A selected graph shows at its bottom right how many times the whole data crossed the
  thresholds and for how long in total.
- "Y range" (max and min) fixes the top or bottom of the Y axis. One side alone also works;
  the empty side stays automatic (if the value is outside the automatic range, the same
  span is shown). Fixed values take priority, also while overlaying.
- Values outside the Y range are not drawn (the line is cut at the top and bottom edges).
- Enter a window size (integer, 2 or more) in "Mov.avg" to draw a moving average
  as a black line (empty to disable).
- "X grid" and "Y grid" set the number of dotted grid lines, "Auto" or 1-10.
  Auto picks the count from the graph size and draws lines at round values
  (90, 95, 100 ...) or round times (every 10 minutes ...). A number divides the axis evenly.
- Check "Thin" and enter N (2 or more) to use one point out of every N. The display,
  tooltip, range statistics and the "Visible graphs only" CSV/TSV export use the thinned
  data. Overlaid lines follow the graph they are overlaid on.
- "Ov. scale" sets how overlaid lines are scaled (kept for each overlay group).
  * Single axis (same as base): drawn on the same axis as the first line.
  * Right axis: the overlaid lines get their own axis on the right.
  * Normalized: every line is scaled to 0-100% to compare shapes only.

* Legend and overlays
- Above each graph, the lines are listed as "G1 Src1 name" with color marks.
  Overlaid lines get different colors even when a single graph color is selected.
  Hover over a shortened name to see it in full, with the file name.
- An overlaid graph has its group number (Ov1 ...) at the top left, as in the column list.
- Right-click a legend entry and choose "Remove (name)" to take the line out. If lines were
  overlaid on it, the first of them takes over the graph. Removing every line leaves one
  empty graph.

* Order, heights and columns
- Drag the divider between graphs to change their heights. "Reset Height" makes the
  selected graph's height equal again, "ALL" all of them.
- Drag the handle (dots) at the top left of a graph to reorder graphs.
  Drop it at the center of a row (blue frame) to overlay it onto that graph (Esc cancels).
  Drag an overlaid line's legend entry (G2 ...) and drop it between rows or at the right
  edge of a column to separate it there. Dropping it on another graph moves the overlay.
  Drop it at the right edge of a column (blue band) to move it to a new column on the right.
  It can also go between columns (up to 10; empty columns are removed). The menu
  "View > Back to 1 column" puts all graphs back into one column.
- Common actions are also in the "Actions" and "View" menus.
- The arrow button at the top right of the side panel (or Ctrl+B) closes the panel, leaving a
  narrow strip (reset scale and heights, plot windows, Save BMP, Copy).
  Press it again (or Ctrl+B) to reopen the panel. With both panels folded, two strips remain.

[3. Zoom and pan]
- Mouse wheel: zoom in or out around the cursor
- Left drag: scroll (pan) sideways
- "Sync zoom": zooming one graph zooms all graphs by the same ratio.
- "Sync time scale": all graphs take the time per grid division of the top graph
  (each center time is kept), and follow later zooms. Use it to compare wave shapes of data
  whose start times differ. "Sync zoom" is unavailable meanwhile.
- "Sync pan": dragging one graph moves all graphs by the same amount.
- "Sync date/time": all graphs take the date/time range of the top graph and follow later
  zooms and pans. Use it to view data at the same date and time. "Sync zoom",
  "Sync time scale" and "Sync pan" are unavailable meanwhile. "Reset Scale" undoes it.
- "Reset Scale": shows the whole data in the selected graph. "ALL" next to it does all graphs.
- After clicking a graph once, the keyboard also works.
  Left/Right: pan / +,-: zoom (finer steps with Shift) / Home: show all
  Ctrl+Left/Right: jump to the previous or next threshold violation
  Alt+Left/Right (mouse back/forward buttons): previous or next view after zoom and pan
  Ctrl+Z / Ctrl+Y: undo or redo changes to columns in graphs, order, overlays, fields and
                   marks (views go back with Alt+Left; loading data clears the undo steps)

[4. Tooltip and crosshair]
- Hovering over the graph area shows a vertical guide line across all graphs.
- The tooltip shows the time at the cursor and the value of each graph.
- Middle click (wheel click) pins a reference point (blue dashed line). The tooltip then
  also shows the elapsed time (dT) and each value difference (dY) from it.
  Middle click again to remove it. It stays at the same time while panning and zooming.

[5. Statistics of a selection]
- Right-drag on a graph to select a range with a blue dotted rectangle.
- On release, a dialog shows for the selection:
  * Start and end date/time
  * Count, max, min, mean, median, standard deviation
  * RMS, peak-to-peak, and frequency / period (from the spacing of upward crossings of
    the mean; not shown with fewer than 2 crossings; cycles/row and rows for row-number data)
  * Change (end minus start) and change per second / minute / hour
  * Slope, intercept and R^2 of the least-squares line, and the change derived from it
- The rectangle stays until the dialog is closed, and the wheel does not move the graphs.
- Buttons in the dialog:
  * Copy stats: copies the statistics text to the clipboard.
  * Copy raw data too: also copies the times and values as tab-separated text
    (paste directly into Excel and similar apps).
  * Copy image: copies the dialog itself as an image.
  * Record as A: keeps the selection as range A. Select another range and press
    "Record as B & compare" to see both side by side with differences and change rates.

[6. Data Management and Clear Data]
- "Data Management": merge or delete loaded data from a list. "Up" / "Down" reorders the selected data (the order of the source lists).
  "Read..." sets the header row (auto, none or a line number) the range of rows and columns to read, and whether the X axis is the date or the row number, for one item, then reloads it (click a line in the preview to use it as the header). Dropped files are still read automatically.
- "Clear Data": removes all loaded data and returns to the initial state.

[7. Display Settings]
- "Break lines where values are missing": breaks the line at empty or non-numeric values
  (off by default, neighbors are connected). Short gaps may be invisible in wide views.
- "Display Settings": graph colors (per graph or a single color) and the X axis time format
  (preset or free text).
  In free text, %H = hour, %M = minute, %S = second, %f = milliseconds (3 digits).
- The "Auto" time format (default) adapts the format and the number of ticks to the graph
  width and time span (a number in "X grid" becomes the upper limit).
  Below 1 second per division, milliseconds are shown.
- There, or in the menu "View > Theme", choose Follow Windows (default) / Light / Dark.
- "Graph limits" sets the maximum number of graphs and of columns per graph, 1-50 each
  (default 50, to avoid running out of memory).
- The language is in the menu "View > Language": Follow Windows (default) / Japanese / English.

[8. Scatter plot (XY correlation)]
- "Scatter Plot" opens a modeless window: choose any two columns (also from different
  files) for the X and Y axes to see their correlation.
- "View" chooses how to show three or more columns:
  "Color by 3rd" colors points by a third column (blue = small, red = large).
  "Several Y" draws up to 4 Y columns over one X ("Fit each column" for different sizes).
  "All pairs" lays out every pair of up to 5 columns with its correlation r.
  "3D": Z is up ("Up:" switches to Y). Left-drag rotates, the wheel zooms, a double-click resets; points are colored by Z.
  The fit line is shown only with "2 columns".
- "Connect points" joins the points in time order.
- Turn the wheel on the plot to zoom and drag to pan. "Zoom" chooses both axes, X only or
  Y only; turning the wheel on an axis's numbers zooms that axis. "Reset zoom" or a
  double-click shows everything. CSV/TSV output always has all points.
- "Visible range only" limits the data to the range shown in the top graph and follows
  zoom and pan. When off (default), all data of the X column's source is used.
- The time range actually used is shown on the window.
- Point count, correlation r, R^2 and the least-squares line (red) are calculated.
- The main window can still be used while the window is open.
- "Grid lines" with its count box sets the dotted grid. "Color..." changes its color.
- While calculating, the status bar shows the elapsed time.
- "Save CSV" / "Save TSV" save all shown points to the Desktop. "Save BMP" and
  "Copy to Clipboard" save or copy the window as an image.

[9. Histogram]
- "Histogram" opens a modeless window showing the value distribution of one column.
- Bins are set by "Count" or "Width". The count follows Sturges' formula and can be
  overwritten (the last valid value is kept while the field is empty or invalid).
  Up to 500 bins.
- "X axis range (values)" sets the left and right ends (empty follows the data). Values outside are
  not counted and shown as "Outside". Mean and std dev use the counted values.
- "Visible range only" limits the data to the range shown in the top graph.
- The time range actually used is shown on the window.
- "Grid lines" and "Color..." work as in the scatter plot.
- Count, bins, mean and standard deviation are shown.
- "Save CSV" / "Save TSV" save the bin limits and counts to the Desktop. "Save BMP" and
  "Copy to Clipboard" save or copy the window as an image.

[10. FFT (frequency analysis)]
- "FFT" opens a modeless window showing the frequency spectrum of one column.
- Window functions: Rectangular (raw), Hanning, Hamming, Triangular, Blackman, Blackman-Harris, Flat top. Hover over each choice for its characteristics.
- "Visible range only" works as in the histogram.
- Wheel zooms the frequency axis, left drag pans, "Reset zoom" restores it.
  Hover to read frequency and amplitude.
- Grid lines work as in the scatter plot and histogram.
- Sampling frequency, FFT size (N) and number of spectrum points are shown.
- "Save CSV" / "Save TSV" save frequencies and amplitudes to the Desktop. "Save BMP" and
  "Copy to Clipboard" save or copy the window as an image.

[11. Saving files]
- "File > Save as BMP" or the "BMP" button in the side panel saves the graph area.
- "File > Save as PNG" or the "PNG" button saves it as a PNG (smaller than BMP).
- "File > Save as PDF" saves it as a PDF (a single page with an embedded image).
- "Copy to Clipboard" copies the graph image for pasting into other apps.
- "File > Save as CSV / Save as TSV" writes the data as text. Three choices:
  * Everything: all sources and columns, whole period.
  * All data in the visible time range: all sources and columns, limited to the X range
    of the top graph.
  * Visible graphs only: only the graphs on screen, each limited to its own X range
    (thinned when "Thin" is set).
- "CSV" / "TSV" in the side panel save
  "Visible graphs only" in one click.
- Column 1 is the time, the rest are the values. Data with the same time share a row;
  missing cells are left empty.
- The status bar shows the progress (%) while exporting.

[12. Status bar]
- Shows loading progress: file count and elapsed time, ZIP extraction,
  the time each file took and the number of files remaining, and export progress.

[13. Reload and paste]
- F5 (File > Reload) reads the same files again. The layout, view range, thresholds,
  time offsets and calculated columns are kept.
- "File > Follow appended data" checks the files every 2 seconds and reloads those that grew.
  Graphs showing the end move forward with the new data. This choice is not saved.
- Copy a table (with its header row) in Excel or similar and press Ctrl+V to load it.
  While typing in a field, Ctrl+V pastes text as usual.

[14. Time offset and calculated columns]
- "Actions > Time Offset" moves the times of each data set in seconds (rows for row data).
  "Align starts" matches every start to the first data set in the list.
  Turn on "Sync date/time" to compare them on one axis.
  Choose the time zone of the data and the one to show, then "Apply time zones" to fill
  the offsets. Daylight saving time is not detected: pick the matching entry.
  "Line up by waveform": pick a reference column and one to move, then "Find the offset"
  fills in the offset where the shapes match best (cross-correlation; nearer 1 is surer).
- "Actions > Add Calculated Column" makes a new column from a formula. Write columns as [name].
  + - * / ^ ( ) and abs sqrt log10 ln exp diff (change per second), integ (integral over
  time), cumsum (running sum), lpf and hpf (x, cutoff in Hz: first-order low-pass and
  high-pass), bpf (x, low Hz, high Hz: band-pass), movrms (x, seconds: RMS over the last
  seconds), min max (two values) and
  clamp (x, low, high), fit (x, degree 1-6: polynomial fit) and fitexp fitlog fitpow
  (exponential, log and power fits; x is seconds from the first row; add "start, end" in
  seconds to fit only that stretch, e.g. fit([temp], 2, 60, 300)) are available.
  Comparisons > < >= <= == != give 1 when true and 0 when false; combine them with and (&&),
  or (||) and not(x), and pick values with if(condition, value if true, value if false).
  Comparisons are evaluated after + and -. e.g. if([temp] > 80 and [pressure] < 1, 1, 0)
  e.g. [V]*0.001+5 (factor and offset), [V]*[I], diff([pos]), sqrt([ax]^2+[ay]^2),
  integ([flow]), lpf([V], 10)
  Columns of different data sets cannot be combined.
- Right-click a graph and choose "Add Trend Line" to overlay a linear, polynomial (2-6),
  exponential, log or power fit. The formula and R^2 show at the lower left of the graph.
  Fit "All data" or the "Visible range". The window stays open while you zoom and pan, and
  "Visible range" refits to what you see (to skip a start-up, or compare slopes stretch by
  stretch). "Add as Column" turns the fit into a calculated column (fit etc., with the range),
  named "column_type" (plus the time range for "Visible range"); you can edit the name.

[15. Time range, marks, layout and log axis]
- "View > Go to Time Range" (Ctrl+G) shows the start and end you enter.
  "Center on start" keeps the width and centers the start time.
- Point at a graph and press M to put a mark (blue dotted line) at that time.
  "Actions > Marks" edits notes, jumps to and deletes marks (or all of them; Ctrl+Z after
  closing brings them back). Marks appear in saved images. "Clear Data" also removes them.
- "View > Add View" makes a tab with its own set of graphs (tabs appear above the graphs
  when there are two or more). Right-click a tab to close it. Saving a layout saves the
  current tab only.
- "Actions > Find Events" (also on the graph right-click menu, which fills in that graph's
  column and threshold) lists the stretches where a column is above (or below) a value.
  "Shortest" leaves out short ones. Found ranges show as blue bands on the graphs (untick
  to hide), and the main window stays usable while it is open. "Go" shows one;
  "Mark"/"Unmark" and "Mark all"/"Unmark all" put or remove a mark with the condition as
  its note at the start of each.
- "File > Save layout" saves the graph arrangement, columns, thresholds, Y ranges, sync,
  marks and calculated columns to a .hylayout file. "Load layout" finds the data again by
  file name (or else by column name). It may also be loaded before the data: those lines
  appear when a file with the same name is loaded. A .hylayout file can also be dropped or
  passed to the exe together with the data.
- "View > Logarithmic Y axis" switches each graph to a log scale. Values of 0 or less fall
  below the bottom edge. Right axes of "Right axis" and "Normalized" overlays stay linear.
- "dB" in the FFT window shows amplitude in dB (amplitude 1 = 0 dB, 100 dB below the peak).
- "Spectrogram" in the FFT window splits the range into short pieces and shows the strength
  of each frequency over time in color (time across, frequency up, red is strong, 80 dB range).
  CSV/TSV output keeps the amplitude. Ticking it switches a "Rectangular" window to "Hanning"
  (the rectangular window smears the background).

[16. Context menu and XY view]
- Right-click a graph without dragging for a menu: add mark, log Y axis, X axis, show all,
  time range and save as PNG. (Right-drag still shows statistics.)
  "Histogram / Scatter Plot / FFT (Graph N)" open the window with that graph's column
  selected. The scatter plot takes the first two merged lines, or the XY view's axes.
- Under "X axis", choose a column of the same data instead of time for an XY (scatter) view.
  Points in the graph's time range are plotted. With "Sync date/time", zooming or panning
  another graph changes that range. The X range covers the whole column.
  On an XY graph you cannot zoom, pan, add marks or take range statistics, and the moving
  average and difference are not drawn. CSV/TSV output is time and the Y column.
  Not available on merged graphs.
- "X axis (all graphs)" (right-click or the View menu) switches them together. Columns are
  matched by name; graphs without that name are left as they are.
- "Connect points" joins the XY points in time order. When there are too many points for
  lines, dots are shown and the title says so.
"#;

const FEATURES_EN: &str = r#"
[Features]
- Load up to 32 data sets at once (processed one at a time to save memory).
- Show many graphs (up to 50 by default, set in Display Settings), each with its own source and column.
- Drop folders or ZIP files (searched up to 2 levels).
- Zoom with the wheel, pan by dragging, and sync graphs.
- Right-drag a range for statistics (max, min, mean, median, standard deviation, change, fit).
- Save the graph area as BMP, PNG or PDF, or copy it to the clipboard.
- Reload with F5 (or follow appended data) and load a copied table with Ctrl+V.
- Time offsets, calculated columns, go to a date/time, marks with notes.
- Save and load layouts, log Y axis, FFT in dB.
- Export data as CSV / TSV (everything / visible time range / visible graphs).
- Set the number of grid lines for each axis.
- Put columns into graphs from the column list by double-click or drag, and overlay them
  (single axis / right axis / normalized).
- Select a graph by clicking it; the side panel fields then apply to that graph ("ALL" copies).
- Drag dividers to adjust graph heights.
- Upper and lower thresholds per graph with highlighting and jump to violations.
- Moving average, thinning and fixed Y range per graph.
- Merge, delete and clear loaded data.
- Copy statistics as text, raw data or image.
- Compare two ranges (A and B).
- Scatter plot, histogram and FFT windows.
- Reference point by middle click to read dT and dY.
- High DPI support, also across monitors with different scaling.
- The single exe runs as it is. On exit it saves the theme, language, display settings,
  open panels, window position and so on to Hayanami.ini in the same folder
  (delete the file to restore the defaults).
- Japanese and English user interface.

[Supported file formats]
- CSV (.csv, comma separated) and TSV (.tsv, tab separated).
- A .csv whose rows all have the same number of semicolons is read as semicolon separated,
  with commas in values as decimal points (21,5 is 21.5, 1.013,25 is 1013.25).
- The first date column from the left becomes the X axis.
  e.g. 2026/01/31, 2026-01-31 12:34, 2026/01/31 12:34:56.789, 2026-01-31T12:34:56
  Dates with the year last (31/01/2026, 01.31.2026, ...) are read too. Whether the day or the
  month comes first is decided by a number above 12; otherwise "Display Settings" decides.
- Without a date column, a numeric column whose header contains unix, epoch or posix (or is
  timestamp) is read as UNIX time (s, ms, us or ns by size) and shown in local time.
- Without a date column, the X axis is the row number (first data row = 1).
  Rates are then "per row" and FFT frequencies "cycles/row". Such data cannot be matched
  with dated data in date/time sync, difference or scatter plot.
- A header row is used for column names. Lines before the table are skipped.
- Non-numeric columns (text, second and later date columns) are not shown.
"#;

const VERSION_EN: &str = concat!(
    "\nHayanami (Waveform Viewer)\nVersion: ",
    env!("CARGO_PKG_VERSION"),
    "\n",
    r#"
A Windows viewer for comparing time series from multiple data files as graphs.
Just drag and drop files to draw waveforms, overlay two data sets,
or compare different columns of the same file.

Built with: Rust / egui (eframe)
Compiler: rustc (GNU toolchain)

Disclaimer
The developer accepts no liability for any direct or indirect damage caused by using
this tool. Treat analysis results as reference values.
"#
);
