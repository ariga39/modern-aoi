use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Zh,
    En,
    Ja,
}
impl Lang {
    pub fn load(data: &Path) -> Result<Self> {
        let file = data.join("language.json");
        launcher::local(&file)?;
        if file.try_exists()? {
            Ok(serde_json::from_slice(&fs::read(file)?)?)
        } else {
            Ok(Self::default())
        }
    }
    pub fn save(self, data: &Path) -> Result<()> {
        launcher::directory(data)?;
        let file = data.join("language.json");
        launcher::local(&file)?;
        let mut temp = tempfile::NamedTempFile::new_in(data)?;
        serde_json::to_writer(&mut temp, &self)?;
        temp.persist(file)?;
        Ok(())
    }
    pub fn t(self, zh: &str) -> &str {
        if self == Self::Zh {
            return zh;
        }
        let (en, ja) = match zh {
            "安装前将备份 acv_d3d92.dll。还原前请先关闭游戏。" => (
                "ACV mode backs up acv_d3d92.dll before installation. Close the game before restoring.",
                "インストール前に acv_d3d92.dll をバックアップします。復元前にゲームを終了してください。",
            ),
            "实验性 ACV 2× 模式。按 Alt+Enter 切换无边框全屏。" => (
                "Experimental ACV 2×. Use Alt+Enter to toggle borderless fullscreen.",
                "試験版 ACV 2×。Alt+Enter でボーダーレス全画面を切り替えます。",
            ),
            "不挂载素材包 · 仅以 2× 渲染场景" => (
                "No pack · 2× scene only",
                "素材パックなし · シーンのみ 2× 描画",
            ),
            "非商用免费" => ("Free, noncommercial", "非商用無料"),
            "高清素材" => ("HD assets", "HD 素材"),
            "翻译与字体" => ("Translation & fonts", "翻訳とフォント"),
            "代理与运行" => ("Proxy & launch", "プロキシと起動"),
            "搜索游戏" => ("Search games", "ゲーム検索"),
            "输入自定义字体名称" => ("Custom font family", "フォント名を入力"),
            "就绪" => ("Ready", "準備完了"),
            "素材包校验通过" => ("Pack verified", "素材パックを確認しました"),
            "操作失败" => ("Action failed", "操作に失敗しました"),
            "游戏已入库" => ("Game added", "ゲームを追加しました"),
            "正在准备游戏" => ("Preparing game", "起動準備中"),
            "正在准备游戏…" => ("Preparing game…", "起動準備中…"),
            "已启动" => ("Started", "起動しました"),
            "启动失败" => ("Launch failed", "起動に失敗しました"),
            "请等待素材任务结束" => (
                "Wait for verification to finish",
                "検証が終わるまでお待ちください",
            ),
            "已从游戏库移除，游戏文件保持不变" => (
                "Removed from library. Game files are unchanged.",
                "ライブラリから削除しました。ファイルはそのままです。",
            ),
            "已启用高清模式" => ("HD enabled", "HD モードを有効にしました"),
            "原版模式不加载翻译和诊断" => (
                "Original mode disables translation and diagnostics",
                "オリジナルでは翻訳と診断が無効です",
            ),
            "请选择包含 manifest.tsv 和 PNG 的目录" => (
                "Select a folder containing manifest.tsv and PNG files",
                "manifest.tsv と PNG があるフォルダを選択してください",
            ),
            "已有任务在运行" => ("Verification is already running", "検証中です"),
            "正在处理" => ("Verifying", "検証中"),
            "译文" => ("Translation", "翻訳"),
            "没有可用译文" => ("No valid translations", "有効な翻訳がありません"),
            "请输入字体名称" => ("Enter a font name", "フォント名を入力してください"),
            "已还原原版 DLL" => ("Original DLL restored", "元の DLL に戻しました"),
            "游戏库" => ("Library", "ライブラリ"),
            "＋ 添加游戏" => ("＋ Add game", "＋ 追加"),
            "扫描目录" => ("Scan folder", "スキャン"),
            "2× 高清" => ("2× HD", "2× HD"),
            "原版 1×" => ("Original 1×", "オリジナル 1×"),
            "运行中" => ("Running", "実行中"),
            "正在准备…" => ("Preparing…", "準備中…"),
            "▶  开始游戏" => ("▶  Play", "▶  起動"),
            "安装目录" => ("Game folder", "フォルダ"),
            "从库移除" => ("Remove", "一覧から削除"),
            "素材包" => ("Asset packs", "素材パック"),
            "＋ 添加素材包" => ("＋ Add pack", "＋ パック追加"),
            "不挂载素材包  ·  仅使用高清字体与翻译" => (
                "No pack · HD fonts and translation only",
                "パックなし · 高精細フォントと翻訳のみ",
            ),
            "清单已就绪" => ("Manifest present", "マニフェストあり"),
            "缺少清单" => ("Missing manifest", "マニフェストなし"),
            "校验通过" => ("Verified", "検証済み"),
            "未校验" => ("Not verified", "未検証"),
            "目录不可用" => ("Folder unavailable", "フォルダを開けません"),
            "校验素材包" => ("Verify pack", "パックを検証"),
            "取消任务" => ("Cancel", "キャンセル"),
            "任务日志" => ("Activity", "処理ログ"),
            "暂无任务。校验进度会显示在这里。" => (
                "Verification progress will appear here.",
                "ここに検証の進行状況が表示されます。",
            ),
            "游戏文本" => ("Game text", "ゲーム内テキスト"),
            "＋ 添加译文 TSV" => ("＋ Add TSV", "＋ 翻訳 TSV を追加"),
            "原版日文（无翻译）" => ("Original Japanese", "日本語（翻訳なし）"),
            "无法读取" => ("Unreadable", "読み込み不可"),
            "打开文件" => ("Open file", "ファイルを開く"),
            "所在目录" => ("Open folder", "フォルダを開く"),
            "渲染字体" => ("Game font", "ゲームフォント"),
            "应用字体" => ("Apply font", "適用"),
            "诊断日志 · 开启" => ("Diagnostic logging · On", "診断ログ · オン"),
            "诊断日志 · 关闭" => ("Diagnostic logging · Off", "診断ログ · オフ"),
            "打开捕获结果" => ("Open capture", "記録を開く"),
            "诊断目录" => ("Open diagnostics folder", "診断フォルダを開く"),
            "已启用代理，原版已备份为 adm_backup.dll" => (
                "Proxy active · Original saved as adm_backup.dll",
                "プロキシ有効 · 元の DLL は adm_backup.dll に保存済み",
            ),
            "原版" => ("Original", "オリジナル"),
            "无法确认代理状态" => ("Unknown proxy state", "プロキシの状態を確認できません"),
            "2× 显示设置" => ("2× display settings", "2× 表示設定"),
            "呈现后端" => ("Renderer", "描画方式"),
            "显示模式" => ("Display mode", "表示モード"),
            "D3D11（默认）" => ("D3D11 (default)", "D3D11（標準）"),
            "GDI（推荐）" => ("GDI (recommended)", "GDI（推奨）"),
            "GDI（兼容）" => ("GDI (compatibility)", "GDI（互換）"),
            "窗口（可缩放）" => ("Resizable window", "ウィンドウ（サイズ変更可）"),
            "无边框全屏" => ("Borderless fullscreen", "ボーダーレス全画面"),
            "游戏中按 Alt+Enter 切换全屏" => (
                "Press Alt+Enter in game to toggle fullscreen",
                "ゲーム中は Alt+Enter で全画面表示を切り替え",
            ),
            "代理状态" => ("Proxy status", "プロキシの状態"),
            "首次以 2× 模式启动会在游戏目录备份并替换 ADM。还原前请先关闭游戏。" => {
                (
                    "The first 2× launch backs up and replaces ADM in the game folder. Close the game before restoring it.",
                    "初回の 2× 起動時に ADM をバックアップして置き換えます。復元前にゲームを終了してください。",
                )
            }
            "还原原版 DLL" => ("Restore original DLL", "元の DLL に戻す"),
            "打开游戏目录" => ("Open game folder", "ゲームフォルダを開く"),
            "切换到高清模式后启用翻译" => {
                ("Use HD for translation", "翻訳には HD が必要です")
            }
            "原生直启" => ("Native launch", "通常起動"),
            "游戏将从安装目录启动，使用游戏本身的存档和显示设置。" => (
                "Uses the game's own save and display settings.",
                "ゲーム本来のセーブデータと表示設定を使用します。",
            ),
            "添加第一款游戏" => ("Add your first game", "最初のゲームを追加"),
            "选择游戏安装目录，或扫描父目录批量添加游戏。" => (
                "Choose an installation folder or scan a parent folder for games.",
                "インストール先を選択するか、親フォルダをスキャンします。",
            ),
            "选择游戏目录" => ("Choose game folder", "ゲームフォルダを選択"),
            "批量扫描" => ("Scan for games", "一括スキャン"),
            "添加时会自动关联本地高清素材包和中文译文。" => (
                "Matching HD packs and Chinese translations are linked automatically.",
                "対応する HD 素材と中国語訳が自動で関連付けられます。",
            ),
            "已验证 · 2× 高清 + 翻译" => (
                "Verified · 2× HD + translation",
                "動作確認済み · 2× HD ＋ 翻訳",
            ),
            "2× 高清 + 翻译" => ("2× HD + translation", "2× HD ＋ 翻訳"),
            "实验性" => ("Experimental", "試験対応"),
            "此版本未经验证。建议使用原版 1×。启用 2× 会替换 ADM，可能出现显示或输入异常。" => {
                (
                    "Untested version. Use 1× for safety. 2× replaces ADM and may cause display or input issues.",
                    "未確認のバージョンです。1× を推奨します。2× は ADM を置き換えるため、表示や入力に問題が生じる場合があります。",
                )
            }
            "条" => ("entries", "件"),
            "张 PNG" => ("PNGs", "枚の PNG"),
            "尚未生成" => ("Not available yet", "未作成"),
            "请选择 TSV 文件" => ("Select a TSV file", "TSV ファイルを選択してください"),
            "未找到游戏程序" => (
                "No game executable found",
                "ゲームの実行ファイルがありません",
            ),
            "当前已是原版" => ("Already using the original DLL", "既にオリジナルです"),
            "请先关闭正在运行的游戏" => {
                ("Close the running game first", "ゲームを終了してください")
            }
            "请先关闭游戏" => ("Close the game first", "先にゲームを終了してください"),
            "请先选择素材包" => ("Select a pack first", "パックを選択してください"),
            "已取消" => ("Canceled", "キャンセルしました"),
            "编译素材工具" => ("Building asset tool", "素材ツールをビルド中"),
            "游戏目录已变化" => ("Game folder changed", "ゲームフォルダが変更されています"),
            "素材包不完整，请校验或取消挂载" => (
                "Incomplete pack. Verify or deselect it.",
                "パックが不完全です。検証するか選択を解除してください。",
            ),
            "代理与备份状态不一致，请检查游戏目录" => (
                "Proxy and backup conflict. Check the game folder.",
                "プロキシとバックアップが一致しません。",
            ),
            "安装信息已变化，请重新添加游戏" => (
                "Installation changed. Add the game again.",
                "ゲームを追加し直してください。",
            ),
            "游戏文件不完整，缺少 ADM" => ("Missing ADM library", "ADM がありません"),
            "无法确认 DLL 来源，已停止操作" => (
                "Unrecognized DLL. Operation stopped.",
                "不明な DLL のため処理を中止しました。",
            ),
            "已有同一游戏的其他安装目录" => (
                "Another installation is already in the library",
                "別のインストール先が登録されています",
            ),
            "ADM 版本不匹配" => ("ADM version mismatch", "ADM バージョンが一致しません"),
            "需要 32 位 ADM DLL" => (
                "A 32-bit ADM DLL is required",
                "32 ビット版 ADM DLL が必要です",
            ),
            "缺少 DLL 导出表" => (
                "Missing DLL export table",
                "DLL のエクスポートテーブルがありません",
            ),
            "游戏正在部署" => ("Deployment in progress", "適用中です"),
            "无法检查运行中的游戏" => (
                "Unable to check running games",
                "ゲームの実行状態を確認できません",
            ),
            "请将 aoi-assets.exe 放在启动器旁" => (
                "Place aoi-assets.exe next to the launcher",
                "aoi-assets.exe をランチャーと同じフォルダに配置してください",
            ),
            "备份不是原版 DLL" => (
                "Backup is not the original DLL",
                "バックアップが元の DLL ではありません",
            ),
            "未找到匹配的代理 DLL" => (
                "No matching proxy DLL found",
                "対応するプロキシ DLL がありません",
            ),
            "无法编译 x86 代理" => (
                "Failed to build the x86 proxy",
                "x86 プロキシをビルドできません",
            ),
            _ => return zh,
        };
        if self == Self::En { en } else { ja }
    }
    pub fn scanned(self, n: usize) -> String {
        match self {
            Self::Zh => format!("扫描完成，新增 {n} 款游戏"),
            Self::En => format!("Games added: {n}"),
            Self::Ja => format!("{n} 本追加しました"),
        }
    }
}

#[test]
fn persists_language() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(Lang::load(dir.path()).unwrap(), Lang::Zh);
    for lang in [Lang::En, Lang::Ja, Lang::Zh] {
        lang.save(dir.path()).unwrap();
        assert_eq!(Lang::load(dir.path()).unwrap(), lang);
    }
}

#[test]
fn sidebar_and_diagnostic_labels() {
    for s in [
        "非商用免费",
        "诊断日志 · 开启",
        "诊断日志 · 关闭",
        "诊断目录",
    ] {
        assert_eq!(Lang::Zh.t(s), s);
        assert_ne!(Lang::En.t(s), s);
        assert_ne!(Lang::Ja.t(s), s);
        assert_ne!(Lang::En.t(s), Lang::Ja.t(s));
    }
}
