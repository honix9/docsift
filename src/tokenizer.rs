//! Unicode-normalized Western word + CJK bigram tokenizer and snippet highlighter.

use pinyin::ToPinyin;
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

/// Version identifier stored in `meta.tokenizer_version` to guarantee index/query parity.
pub const TOKENIZER_VERSION: &str = "nfkc-cjk-seg-v2";

/// Maximum length of a single buffered run before flushing to avoid pathological tokens.
const MAX_BUFFER_CHARS: usize = 64;

/// Normalizes common Traditional/Regional Chinese technical & office phrases to Simplified equivalents
/// (Curated Simplified/Traditional regional phrase table, zero external dependencies).
pub fn normalize_cjk_phrases(text: &str) -> std::borrow::Cow<'_, str> {
    if text.is_ascii() {
        return std::borrow::Cow::Borrowed(text);
    }
    const PHRASES: &[(&str, &str)] = &[
        ("作業系統", "操作系统"),
        ("人工智慧", "人工智能"),
        ("檔案夾", "文件夹"),
        ("資料夾", "文件夹"),
        ("資料庫", "数据库"),
        ("記憶體", "内存"),
        ("伺服器", "服务器"),
        ("演算法", "算法"),
        ("區塊鏈", "区块链"),
        ("隨身碟", "优盘"),
        ("軟體", "软件"),
        ("硬體", "硬件"),
        ("網路", "网络"),
        ("網絡", "网络"),
        ("資訊", "信息"),
        ("滑鼠", "鼠标"),
        ("列印", "打印"),
        ("專案", "项目"),
        ("營運", "运营"),
        ("品質", "质量"),
        ("程式", "程序"),
        ("預設", "默认"),
        ("介面", "界面"),
        ("螢幕", "屏幕"),
        ("硬碟", "硬盘"),
        ("視訊", "视频"),
        ("音訊", "音频"),
    ];
    let mut out: Option<String> = None;
    for &(from, to) in PHRASES {
        let hay = out.as_deref().unwrap_or(text);
        if hay.contains(from) {
            out = Some(hay.replace(from, to));
        }
    }
    match out {
        Some(s) => std::borrow::Cow::Owned(s),
        None => std::borrow::Cow::Borrowed(text),
    }
}

/// Maps common Traditional Chinese characters to Simplified Chinese so Simplified/Traditional
/// queries and documents match seamlessly in both directions without external dictionaries.
pub fn normalize_cjk_char(ch: char) -> char {
    match ch {
        '軟' => '软',
        '體' => '体',
        '檔' => '档',
        '案' => '案',
        '約' => '约',
        '財' => '财',
        '務' => '务',
        '報' => '报',
        '審' => '审',
        '計' => '计',
        '統' => '统',
        '網' => '网',
        '絡' => '络',
        '資' => '资',
        '訊' => '讯',
        '電' => '电',
        '腦' => '脑',
        '開' => '开',
        '發' => '发',
        '測' => '测',
        '試' => '试',
        '專' => '专',
        '記' => '记',
        '錄' => '录',
        '總' => '总',
        '結' => '结',
        '劃' => '划',
        '會' => '会',
        '議' => '议',
        '紀' => '纪',
        '簽' => '签',
        '協' => '协',
        '條' => '条',
        '編' => '编',
        '號' => '号',
        '稅' => '税',
        '銀' => '银',
        '帳' => '帐',
        '賬' => '账',
        '預' => '预',
        '採' => '采',
        '購' => '购',
        '應' => '应',
        '驗' => '验',
        '質' => '质',
        '標' => '标',
        '準' => '准',
        '規' => '规',
        '範' => '范',
        '營' => '营',
        '運' => '运',
        '業' => '业',
        '員' => '员',
        '門' => '门',
        '組' => '组',
        '織' => '织',
        '領' => '领',
        '導' => '导',
        '監' => '监',
        '執' => '执',
        '調' => '调',
        '處' => '处',
        '違' => '违',
        '證' => '证',
        '據' => '据',
        '問' => '问',
        '責' => '责',
        '歸' => '归',
        '權' => '权',
        '密' => '密',
        '碼' => '码',
        '數' => '数',
        '尋' => '寻',
        '檢' => '检',
        '瀏' => '浏',
        '覽' => '览',
        '壓' => '压',
        '縮' => '缩',
        '圖' => '图',
        '掃' => '扫',
        '識' => '识',
        '別' => '别',
        '簡' => '简',
        '繁' => '繁',
        '學' => '学',
        '習' => '习',
        '機' => '机',
        '經' => '经',
        '濟' => '济',
        '國' => '国',
        '時' => '时',
        '間' => '间',
        '題' => '题',
        '實' => '实',
        '現' => '现',
        '進' => '进',
        '過' => '过',
        '還' => '还',
        '這' => '这',
        '個' => '个',
        '們' => '们',
        '來' => '来',
        '對' => '对',
        '說' => '说',
        '請' => '请',
        '話' => '话',
        '語' => '语',
        '讀' => '读',
        '寫' => '写',
        '讓' => '让',
        '設' => '设',
        '許' => '许',
        '論' => '论',
        '評' => '评',
        '認' => '认',
        '課' => '课',
        '誰' => '谁',
        '謝' => '谢',
        '變' => '变',
        '區' => '区',
        '醫' => '医',
        '華' => '华',
        '單' => '单',
        '賣' => '卖',
        '買' => '买',
        '衛' => '卫',
        '廠' => '厂',
        '廳' => '厅',
        '歷' => '历',
        '曆' => '历',
        '參' => '参',
        '雙' => '双',
        '臺' => '台',
        '啟' => '启',
        '響' => '响',
        '團' => '团',
        '園' => '园',
        '場' => '场',
        '塊' => '块',
        '壞' => '坏',
        '聲' => '声',
        '備' => '备',
        '複' => '复',
        '夠' => '够',
        '夢' => '梦',
        '頭' => '头',
        '獎' => '奖',
        '奧' => '奥',
        '婦' => '妇',
        '孫' => '孙',
        '寬' => '宽',
        '寶' => '宝',
        '將' => '将',
        '層' => '层',
        '屬' => '属',
        '歲' => '岁',
        '島' => '岛',
        '嶺' => '岭',
        '幣' => '币',
        '師' => '师',
        '帶' => '带',
        '幫' => '帮',
        '幹' => '干',
        '廣' => '广',
        '庫' => '库',
        '廢' => '废',
        '異' => '异',
        '棄' => '弃',
        '張' => '张',
        '強' => '强',
        '彈' => '弹',
        '當' => '当',
        '彙' => '汇',
        '徵' => '征',
        '憶' => '忆',
        '態' => '态',
        '懷' => '怀',
        '慶' => '庆',
        '憂' => '忧',
        '憲' => '宪',
        '戰' => '战',
        '戶' => '户',
        '擴' => '扩',
        '揚' => '扬',
        '換' => '换',
        '損' => '损',
        '擇' => '择',
        '擊' => '击',
        '擔' => '担',
        '擠' => '挤',
        '擬' => '拟',
        '擺' => '摆',
        '擾' => '扰',
        '攝' => '摄',
        '敵' => '敌',
        '斷' => '断',
        '無' => '无',
        '舊' => '旧',
        '暢' => '畅',
        '暫' => '暂',
        '曉' => '晓',
        '書' => '书',
        '術' => '术',
        '殺' => '杀',
        '雜' => '杂',
        '楊' => '杨',
        '極' => '极',
        '構' => '构',
        '樣' => '样',
        '樹' => '树',
        '橋' => '桥',
        '欄' => '栏',
        '歡' => '欢',
        '歐' => '欧',
        '殘' => '残',
        '畢' => '毕',
        '氣' => '气',
        '漢' => '汉',
        '決' => '决',
        '沒' => '没',
        '溝' => '沟',
        '溫' => '温',
        '滅' => '灭',
        '滯' => '滞',
        '滿' => '满',
        '漲' => '涨',
        '漸' => '渐',
        '潔' => '洁',
        '潛' => '潜',
        '潤' => '润',
        '濃' => '浓',
        '濤' => '涛',
        '濫' => '滥',
        '濱' => '滨',
        '灣' => '湾',
        '災' => '灾',
        '為' => '为',
        '爲' => '为',
        '烏' => '乌',
        '煙' => '烟',
        '煩' => '烦',
        '煉' => '炼',
        '熱' => '热',
        '燈' => '灯',
        '燒' => '烧',
        '爐' => '炉',
        '爭' => '争',
        '爺' => '爷',
        '爾' => '尔',
        '牆' => '墙',
        '牽' => '牵',
        '猶' => '犹',
        '獨' => '独',
        '獲' => '获',
        '獻' => '献',
        '環' => '环',
        '產' => '产',
        '畝' => '亩',
        '畫' => '画',
        '疇' => '畴',
        '疊' => '叠',
        '療' => '疗',
        '盤' => '盘',
        '盧' => '卢',
        '眾' => '众',
        '確' => '确',
        '礙' => '碍',
        '礦' => '矿',
        '禮' => '礼',
        '禍' => '祸',
        '離' => '离',
        '種' => '种',
        '稱' => '称',
        '穩' => '稳',
        '積' => '积',
        '窮' => '穷',
        '竊' => '窃',
        '競' => '竞',
        '筆' => '笔',
        '節' => '节',
        '築' => '筑',
        '篩' => '筛',
        '籌' => '筹',
        '籠' => '笼',
        '類' => '类',
        '糧' => '粮',
        '緊' => '紧',
        '紅' => '红',
        '級' => '级',
        '納' => '纳',
        '紙' => '纸',
        '紛' => '纷',
        '細' => '细',
        '終' => '终',
        '絕' => '绝',
        '給' => '给',
        '絲' => '丝',
        '綜' => '综',
        '綠' => '绿',
        '維' => '维',
        '緒' => '绪',
        '線' => '线',
        '練' => '练',
        '緩' => '缓',
        '締' => '缔',
        '緣' => '缘',
        '縣' => '县',
        '縱' => '纵',
        '績' => '绩',
        '繞' => '绕',
        '繪' => '绘',
        '繼' => '继',
        '續' => '续',
        '纖' => '纤',
        '罰' => '罚',
        '罷' => '罢',
        '羅' => '罗',
        '義' => '义',
        '聯' => '联',
        '聰' => '聪',
        '職' => '职',
        '聽' => '听',
        '肅' => '肃',
        '勝' => '胜',
        '脈' => '脉',
        '脫' => '脱',
        '腳' => '脚',
        '臉' => '脸',
        '臨' => '临',
        '與' => '与',
        '興' => '兴',
        '舉' => '举',
        '艦' => '舰',
        '艱' => '艰',
        '藝' => '艺',
        '榮' => '荣',
        '萬' => '万',
        '葉' => '叶',
        '蓋' => '盖',
        '藍' => '蓝',
        '藥' => '药',
        '蘇' => '苏',
        '蘋' => '苹',
        '蘭' => '兰',
        '虧' => '亏',
        '蟲' => '虫',
        '雖' => '虽',
        '補' => '补',
        '裝' => '装',
        '製' => '制',
        '襲' => '袭',
        '見' => '见',
        '視' => '视',
        '親' => '亲',
        '覺' => '觉',
        '觀' => '观',
        '觸' => '触',
        '訂' => '订',
        '討' => '讨',
        '講' => '讲',
        '訪' => '访',
        '訴' => '诉',
        '詞' => '词',
        '譯' => '译',
        '詩' => '诗',
        '誠' => '诚',
        '誕' => '诞',
        '詢' => '询',
        '該' => '该',
        '詳' => '详',
        '誤' => '误',
        '談' => '谈',
        '諸' => '诸',
        '諾' => '诺',
        '謠' => '谣',
        '謹' => '谨',
        '譜' => '谱',
        '護' => '护',
        '譽' => '誉',
        '豐' => '丰',
        '貝' => '贝',
        '貞' => '贞',
        '負' => '负',
        '貢' => '贡',
        '貧' => '贫',
        '貨' => '货',
        '販' => '贩',
        '貪' => '贪',
        '貫' => '贯',
        '貴' => '贵',
        '貸' => '贷',
        '費' => '费',
        '貼' => '贴',
        '貿' => '贸',
        '賀' => '贺',
        '賈' => '贾',
        '賓' => '宾',
        '賜' => '赐',
        '賞' => '赏',
        '賠' => '赔',
        '賢' => '贤',
        '賦' => '赋',
        '賭' => '赌',
        '賴' => '赖',
        '賺' => '赚',
        '賽' => '赛',
        '贈' => '赠',
        '贊' => '赞',
        '贏' => '赢',
        '趨' => '趋',
        '躍' => '跃',
        '軌' => '轨',
        '軍' => '军',
        '軒' => '轩',
        '較' => '较',
        '載' => '载',
        '輔' => '辅',
        '輕' => '轻',
        '輛' => '辆',
        '輝' => '辉',
        '輩' => '辈',
        '輪' => '轮',
        '輯' => '辑',
        '輸' => '输',
        '轉' => '转',
        '辦' => '办',
        '辭' => '辞',
        '辯' => '辩',
        '農' => '农',
        '遠' => '远',
        '連' => '连',
        '遲' => '迟',
        '適' => '适',
        '選' => '选',
        '遺' => '遗',
        '邁' => '迈',
        '郵' => '邮',
        '鄰' => '邻',
        '鄭' => '郑',
        '釋' => '释',
        '針' => '针',
        '釣' => '钓',
        '鈔' => '钞',
        '鈕' => '钮',
        '鈞' => '钧',
        '鈴' => '铃',
        '鐵' => '铁',
        '銅' => '铜',
        '銘' => '铭',
        '銷' => '销',
        '鎖' => '锁',
        '銳' => '锐',
        '錯' => '错',
        '錫' => '锡',
        '鋼' => '钢',
        '錢' => '钱',
        '錦' => '锦',
        '鍵' => '键',
        '鍾' => '钟',
        '鎮' => '镇',
        '鏡' => '镜',
        '鑑' => '鉴',
        '鑒' => '鉴',
        '鑄' => '铸',
        '長' => '长',
        '閃' => '闪',
        '閉' => '闭',
        '閒' => '闲',
        '悶' => '闷',
        '閘' => '闸',
        '鬧' => '闹',
        '聞' => '闻',
        '閥' => '阀',
        '閣' => '阁',
        '閱' => '阅',
        '闆' => '板',
        '闊' => '阔',
        '關' => '关',
        '闡' => '阐',
        '隊' => '队',
        '陽' => '阳',
        '陰' => '阴',
        '陣' => '阵',
        '階' => '阶',
        '際' => '际',
        '陸' => '陆',
        '陳' => '陈',
        '險' => '险',
        '隨' => '随',
        '隱' => '隐',
        '難' => '难',
        '雲' => '云',
        '靈' => '灵',
        '靜' => '静',
        '頁' => '页',
        '頂' => '顶',
        '項' => '项',
        '順' => '顺',
        '須' => '须',
        '頑' => '顽',
        '頓' => '顿',
        '頗' => '颇',
        '頻' => '频',
        '額' => '额',
        '顏' => '颜',
        '願' => '愿',
        '顧' => '顾',
        '顯' => '显',
        '風' => '风',
        '飛' => '飞',
        '飯' => '饭',
        '飲' => '饮',
        '飾' => '饰',
        '飽' => '饱',
        '餅' => '饼',
        '養' => '养',
        '餐' => '餐',
        '餘' => '余',
        '館' => '馆',
        '馬' => '马',
        '驅' => '驱',
        '駁' => '驳',
        '駐' => '驻',
        '駕' => '驾',
        '駛' => '驶',
        '駝' => '驼',
        '駭' => '骇',
        '驚' => '惊',
        '髮' => '发',
        '鬱' => '郁',
        '魚' => '鱼',
        '魯' => '鲁',
        '鮮' => '鲜',
        '鳥' => '鸟',
        '鳴' => '鸣',
        '鳳' => '凤',
        '鴻' => '鸿',
        '鹽' => '盐',
        '麗' => '丽',
        '麥' => '麦',
        '麵' => '面',
        '黃' => '黄',
        '點' => '点',
        '黨' => '党',
        '齊' => '齐',
        '齋' => '斋',
        '齒' => '齿',
        '齡' => '龄',
        '龍' => '龙',
        '龐' => '庞',
        '龜' => '龟',
        other => other,
    }
}

/// Reports whether `ch` falls in CJK Unified Ideographs, Hiragana/Katakana, or Hangul ranges.
pub fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x3040..=0x30FF
            | 0xAC00..=0xD7AF
    )
}

/// Splits a mixed-case Western identifier into lowercase sub-words at camelCase, PascalCase,
/// acronym (`HTTPTimeout` -> `["http", "timeout"]`), and digit-to-uppercase (`v2Api` -> `["v2", "api"]`)
/// boundaries. Returns `None` when the token has no internal case transition (zero bloat for normal prose).
pub fn split_camel_identifier(raw: &str) -> Option<Vec<String>> {
    if raw.len() < 3 {
        return None;
    }
    let chars: Vec<char> = raw.chars().collect();
    if chars.len() < 3 {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    let mut start = 0usize;

    for i in 1..chars.len() {
        let prev = chars[i - 1];
        let curr = chars[i];
        let next = chars.get(i + 1).copied();

        let is_split = ((prev.is_lowercase() || prev.is_ascii_digit()) && curr.is_uppercase())
            || (prev.is_uppercase()
                && curr.is_uppercase()
                && next.is_some_and(|n| n.is_lowercase()));

        if is_split {
            let seg: String = chars[start..i]
                .iter()
                .flat_map(|c| c.to_lowercase())
                .collect();
            if !seg.is_empty() {
                parts.push(seg);
            }
            start = i;
        }
    }

    if start == 0 {
        return None;
    }
    let tail: String = chars[start..]
        .iter()
        .flat_map(|c| c.to_lowercase())
        .collect();
    if !tail.is_empty() {
        parts.push(tail);
    }
    if parts.len() >= 2 {
        Some(parts)
    } else {
        None
    }
}

/// Splits `text` into NFKC-normalized searchable tokens (lowercased Western words + CJK bigrams).
pub fn tokenize(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }

    let mut tokens = Vec::new();
    let mut buf: Vec<char> = Vec::new();
    let mut buf_is_cjk: Option<bool> = None;

    let flush = |tokens: &mut Vec<String>, buf: &mut Vec<char>, buf_is_cjk: &mut Option<bool>| {
        if buf.is_empty() {
            return;
        }
        if *buf_is_cjk == Some(true) {
            if buf.len() == 1 {
                tokens.push(buf[0].to_string());
            } else {
                let run: String = buf.iter().collect();
                tokens.extend(crate::cjk_seg::segment_cjk_for_fts(&run));
            }
        } else {
            let word: String = buf.iter().flat_map(|c| c.to_lowercase()).collect();
            if !word.is_empty() {
                tokens.push(word);
            }
        }
        buf.clear();
        *buf_is_cjk = None;
    };

    let norm_text = normalize_cjk_phrases(text);
    for ch in norm_text.nfkc() {
        if is_cjk(ch) {
            if buf_is_cjk == Some(false) {
                flush(&mut tokens, &mut buf, &mut buf_is_cjk);
            }
            buf.push(normalize_cjk_char(ch));
            buf_is_cjk = Some(true);
        } else if ch.is_alphanumeric() {
            if buf_is_cjk == Some(true) {
                flush(&mut tokens, &mut buf, &mut buf_is_cjk);
            }
            buf.push(ch);
            buf_is_cjk = Some(false);
        } else {
            flush(&mut tokens, &mut buf, &mut buf_is_cjk);
        }

        if buf.len() > MAX_BUFFER_CHARS {
            // Preserve bigram continuity across chunk boundaries for long CJK runs.
            let carry = if buf_is_cjk == Some(true) {
                buf.last().copied()
            } else {
                None
            };
            flush(&mut tokens, &mut buf, &mut buf_is_cjk);
            if let Some(last_cjk) = carry {
                buf.push(last_cjk);
                buf_is_cjk = Some(true);
            }
        }
    }

    flush(&mut tokens, &mut buf, &mut buf_is_cjk);
    tokens
}

/// Formats tokenized text as a space-separated string suitable for FTS5 insertion.
///
/// Inserts a lightweight non-CJK boundary marker (`xbk`) whenever two CJK runs are separated
/// by punctuation, brackets, whitespace, or newlines so FTS5 phrase queries (such as `"年 会"`)
/// never falsely bridge across clause boundaries like `"2025年，会上..."` or `"2025年\n会场"`.
pub fn fts_tokens(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut out: Vec<String> = Vec::new();
    let mut buf: Vec<char> = Vec::new();
    let mut buf_is_cjk: Option<bool> = None;
    let mut prev_ended_cjk = false;
    let mut saw_separator_since_cjk = false;

    let flush = |out: &mut Vec<String>,
                 buf: &mut Vec<char>,
                 buf_is_cjk: &mut Option<bool>,
                 prev_ended_cjk: &mut bool,
                 saw_sep: &mut bool| {
        if buf.is_empty() {
            return;
        }
        if *buf_is_cjk == Some(true) {
            if *prev_ended_cjk && *saw_sep {
                out.push("xbk".to_string());
            }
            if buf.len() == 1 {
                out.push(buf[0].to_string());
            } else {
                let run: String = buf.iter().collect();
                out.extend(crate::cjk_seg::segment_cjk_for_fts(&run));
            }
            *prev_ended_cjk = true;
            *saw_sep = false;
        } else {
            let raw_word: String = buf.iter().collect();
            let word: String = buf.iter().flat_map(|c| c.to_lowercase()).collect();
            if !word.is_empty() {
                out.push(word);
                if let Some(parts) = split_camel_identifier(&raw_word) {
                    out.extend(parts);
                }
                *prev_ended_cjk = false;
                *saw_sep = false;
            }
        }
        buf.clear();
        *buf_is_cjk = None;
    };

    let norm_text = normalize_cjk_phrases(text);
    for ch in norm_text.nfkc() {
        if is_cjk(ch) {
            if buf_is_cjk == Some(false) {
                flush(
                    &mut out,
                    &mut buf,
                    &mut buf_is_cjk,
                    &mut prev_ended_cjk,
                    &mut saw_separator_since_cjk,
                );
            }
            buf.push(normalize_cjk_char(ch));
            buf_is_cjk = Some(true);
        } else if ch.is_alphanumeric() {
            if buf_is_cjk == Some(true) {
                flush(
                    &mut out,
                    &mut buf,
                    &mut buf_is_cjk,
                    &mut prev_ended_cjk,
                    &mut saw_separator_since_cjk,
                );
            }
            buf.push(ch);
            buf_is_cjk = Some(false);
        } else {
            flush(
                &mut out,
                &mut buf,
                &mut buf_is_cjk,
                &mut prev_ended_cjk,
                &mut saw_separator_since_cjk,
            );
            if prev_ended_cjk {
                saw_separator_since_cjk = true;
            }
        }

        if buf.len() > MAX_BUFFER_CHARS {
            let carry = if buf_is_cjk == Some(true) {
                buf.last().copied()
            } else {
                None
            };
            flush(
                &mut out,
                &mut buf,
                &mut buf_is_cjk,
                &mut prev_ended_cjk,
                &mut saw_separator_since_cjk,
            );
            if let Some(last_cjk) = carry {
                buf.push(last_cjk);
                buf_is_cjk = Some(true);
            }
        }
    }

    flush(
        &mut out,
        &mut buf,
        &mut buf_is_cjk,
        &mut prev_ended_cjk,
        &mut saw_separator_since_cjk,
    );
    out.join(" ")
}

/// Tokenizes a filename into standard FTS tokens plus Chinese Pinyin full-spelling and initials
/// so queries like `cwbb` or `caiwubaobiao` match `2026财务报表.xlsx` instantly.
pub fn filename_fts_tokens(filename: &str) -> String {
    let mut tokens: Vec<String> = fts_tokens(filename)
        .split_whitespace()
        .map(str::to_string)
        .collect();

    let mut run_full = String::new();
    let mut run_initials = String::new();
    let mut run_syllables: Vec<String> = Vec::new();

    let flush_pinyin = |tokens: &mut Vec<String>,
                        full: &mut String,
                        initials: &mut String,
                        syllables: &mut Vec<String>| {
        if syllables.is_empty() {
            return;
        }
        if syllables.len() >= 2 {
            if !full.is_empty() && !tokens.contains(full) {
                tokens.push(full.clone());
            }
            if !initials.is_empty() && !tokens.contains(initials) {
                tokens.push(initials.clone());
            }
        }
        for syl in syllables.drain(..) {
            if !syl.is_empty() && !tokens.contains(&syl) {
                tokens.push(syl);
            }
        }
        full.clear();
        initials.clear();
    };

    for ch in filename.nfkc() {
        if let Some(py) = ch.to_pinyin() {
            let plain = py.plain().to_ascii_lowercase();
            if let Some(first) = plain.chars().next() {
                run_full.push_str(&plain);
                run_initials.push(first);
                run_syllables.push(plain);
            }
        } else {
            flush_pinyin(
                &mut tokens,
                &mut run_full,
                &mut run_initials,
                &mut run_syllables,
            );
        }
    }
    flush_pinyin(
        &mut tokens,
        &mut run_full,
        &mut run_initials,
        &mut run_syllables,
    );

    tokens.join(" ")
}

/// Extracts a UTF-8 safe context snippet around the first regex match in `body`.
pub fn highlight_regex_span(body: &str, re: &Regex, window: usize) -> Option<String> {
    let m = re.find(body)?;
    let match_char_idx = body[..m.start()].chars().count();
    let chars: Vec<char> = body.chars().collect();
    let start = match_char_idx.saturating_sub(window);
    let end = (match_char_idx + window).min(chars.len());
    let mut snippet = String::with_capacity((end - start) * 2 + 6);
    if start > 0 {
        snippet.push_str("...");
    }
    for &ch in &chars[start..end] {
        snippet.push(ch);
    }
    if end < chars.len() {
        snippet.push_str("...");
    }
    Some(snippet)
}

/// Returns true if `text` contains at least one whole query term (NFKC + lowercase + T2S).
pub fn contains_any_whole_term(text: &str, terms: &[String]) -> bool {
    if text.is_empty() || terms.is_empty() {
        return false;
    }
    let lower_chars: Vec<char> = text
        .nfkc()
        .flat_map(|c| c.to_lowercase())
        .map(normalize_cjk_char)
        .collect();
    for term in terms {
        let clean = term.trim().trim_end_matches('*');
        if clean.is_empty() {
            continue;
        }
        let needle: Vec<char> = clean
            .nfkc()
            .flat_map(|c| c.to_lowercase())
            .map(normalize_cjk_char)
            .collect();
        if !needle.is_empty()
            && needle.len() <= lower_chars.len()
            && lower_chars
                .windows(needle.len())
                .any(|win| win == needle.as_slice())
        {
            return true;
        }
    }
    false
}

/// Extracts a UTF-8 safe context snippet of `±window` characters around the first exact match
/// of any whole term in `terms`. Returns `None` if none of `terms` occur in `body`.
pub fn highlight_span_strict(body: &str, terms: &[String], window: usize) -> Option<String> {
    if body.is_empty() || terms.is_empty() {
        return None;
    }

    let chars: Vec<char> = body.chars().collect();
    let lower_chars: Vec<char> = chars
        .iter()
        .map(|c| normalize_cjk_char(c.to_lowercase().next().unwrap_or(*c)))
        .collect();

    let mut match_pos: Option<usize> = None;
    for term in terms {
        let clean = term.trim().trim_end_matches('*');
        if clean.is_empty() {
            continue;
        }
        let needle: Vec<char> = clean
            .nfkc()
            .flat_map(|c| c.to_lowercase())
            .map(normalize_cjk_char)
            .collect();
        if needle.is_empty() || needle.len() > lower_chars.len() {
            continue;
        }
        if let Some(idx) = lower_chars
            .windows(needle.len())
            .position(|win| win == needle.as_slice())
        {
            match_pos = Some(match match_pos {
                Some(prev) => prev.min(idx),
                None => idx,
            });
            break;
        }
    }

    let pos = match_pos?;
    let start = pos.saturating_sub(window);
    let end = (pos + window).min(chars.len());
    let mut snippet = String::with_capacity((end - start) * 2 + 6);
    if start > 0 {
        snippet.push_str("...");
    }
    for &ch in &chars[start..end] {
        snippet.push(ch);
    }
    if end < chars.len() {
        snippet.push_str("...");
    }
    Some(snippet)
}

/// Extracts a UTF-8 safe context snippet of `±window` characters around the first matched term.
pub fn highlight_span(body: &str, terms: &[String], window: usize) -> String {
    if body.is_empty() {
        return String::new();
    }
    if let Some(found) = highlight_span_strict(body, terms, window) {
        return found;
    }
    let chars: Vec<char> = body.chars().collect();
    let end = chars.len().min(window.saturating_mul(2));
    chars[..end].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizes_ascii_and_fullwidth_nfkc() {
        assert_eq!(tokenize("Hello, World!"), vec!["hello", "world"]);
        assert_eq!(tokenize("ＡＢＣ１２３"), vec!["abc123"]);
    }

    #[test]
    fn tokenizes_cjk_into_bigrams_matching_substrings() {
        // Known adjacent words segment cleanly without cross-word glue tokens ("器学" suppressed)
        let toks = tokenize("机器学习");
        assert_eq!(toks, vec!["机器", "学习"]);
        let query = tokenize("学习");
        assert_eq!(query, vec!["学习"]);
        assert!(toks.contains(&query[0]));
        assert_eq!(tokenize("单"), vec!["单"]);
        // Out-of-vocabulary proper nouns emit single chars matched adjacently via FTS5 phrase
        assert_eq!(tokenize("丹东港"), vec!["丹", "东", "港"]);
        // Cross-word false hit eliminated at index time: "联合作业" -> ["联合", "作业"] (no "合作")
        assert_eq!(tokenize("联合作业"), vec!["联合", "作业"]);
    }

    #[test]
    fn separates_mixed_cjk_and_western_runs() {
        assert_eq!(
            tokenize("Rust机器学习2026版"),
            vec!["rust", "机器", "学习", "2026", "版"]
        );
    }

    #[test]
    fn extracts_utf8_safe_snippet() {
        let body = "这是一段用于测试中文高亮片段提取的示例文本，里面包含机器学习和索引引擎。";
        let snippet = highlight_span(body, &["学习".to_string()], 8);
        assert!(snippet.contains("学习"));
        assert!(snippet.starts_with("..."));
    }

    #[test]
    fn generates_pinyin_full_and_initial_tokens_for_filenames() {
        let toks = filename_fts_tokens("2026财务报表.xlsx");
        assert!(toks.contains("财务"));
        assert!(toks.contains("caiwubaobiao"), "got: {toks}");
        assert!(toks.contains("cwbb"), "got: {toks}");
        assert!(toks.contains("xlsx"));
    }

    #[test]
    fn splits_camel_pascal_acronym_and_snake_identifiers() {
        assert_eq!(
            split_camel_identifier("getUserProfile"),
            Some(vec!["get".into(), "user".into(), "profile".into()])
        );
        assert_eq!(
            split_camel_identifier("HTTPTimeoutMs"),
            Some(vec!["http".into(), "timeout".into(), "ms".into()])
        );
        assert_eq!(
            split_camel_identifier("parseInvoicePDF"),
            Some(vec!["parse".into(), "invoice".into(), "pdf".into()])
        );
        assert_eq!(
            split_camel_identifier("v2ApiClient"),
            Some(vec!["v2".into(), "api".into(), "client".into()])
        );
        // Normal prose, ALL_CAPS+digits, and lowercase+digits must NOT bloat the index.
        assert_eq!(split_camel_identifier("Hello"), None);
        assert_eq!(split_camel_identifier("ISO27001"), None);
        assert_eq!(split_camel_identifier("f001"), None);
        assert_eq!(split_camel_identifier("README"), None);

        // fts_tokens emits compound + split parts for camelCase, and splits snake_case on `_`.
        assert_eq!(
            fts_tokens("getUserProfile sync_ledger_records HTTPTimeoutMs"),
            "getuserprofile get user profile sync ledger records httptimeoutms http timeout ms"
        );
        // filename_fts_tokens inherits camelCase splitting so `Controller` matches `OrderController.ts`.
        let fname = filename_fts_tokens("OrderController.ts");
        assert!(fname.contains("ordercontroller"), "got: {fname}");
        assert!(fname.contains("order"), "got: {fname}");
        assert!(fname.contains("controller"), "got: {fname}");
    }

    #[test]
    fn normalizes_traditional_and_simplified_chinese_equivalently() {
        assert_eq!(tokenize("軟件開發財務報表"), tokenize("软件开发财务报表"));
        assert_eq!(
            tokenize("軟體開發與記憶體資料庫"),
            tokenize("软件开发与内存数据库")
        );
        assert_eq!(
            tokenize("專案伺服器品質報告"),
            tokenize("项目服务器质量报告")
        );
        assert_eq!(tokenize("合約審計報告"), tokenize("合约审计报告"));
        let snip = highlight_span(
            "這是一份關於財務報表審計的檔案",
            &["财务报表".to_string()],
            6,
        );
        assert!(snip.contains("財務報表"), "got: {snip}");
    }
}
