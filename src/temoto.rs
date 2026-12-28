//! Temoto：左右手修正模型（雙向 GRU）。TemotoAI-1 從玩家手元影片學來，TemotoAI-2（山吹）只用手標譜面訓練。
//! TemotoAI-3（萌黄）是 TemotoAI-2 浅葱照原樣跑完之後，再把整首譜攤開來看一次、前後一起選手（`shape.rs`）。
//!
//! 流程：V3 先求解 → 依譜面與 V3 的手算出每顆音符的特徵 → 模型估每顆用右手的機率
//! → 以模型的手當限制重新求解（照標註求解的同一套機制），保證動作做得到。
//!
//! 兩種架構：
//! - 逐顆（tokiwa、akane）：整首一次跑完逐顆 GRU。
//! - 分組（ruri）：逐顆 GRU → 每個自動分組取平均 → 組與組之間的 GRU → 組的打法
//!   （全左、全右、左起交替、右起交替、自由）與逐顆的手；有規則的分組整組套用修正。
//!
//! 特徵與網路必須和訓練程式（J:\MaiMotionML\build_data.py、train.py；分組架構在
//! J:\MaiMotionML\g1）完全一致；`tests/temoto.rs` 用 PyTorch 算好的參考機率比對。
use crate::model::*;
use crate::scoring_v3::TuningV3;
use crate::shape::{HandOutlook, ShapeInput, ShapeModel};
use crate::solver::{self, HandRules};
use std::collections::HashMap;
use std::sync::OnceLock;

/// 支援的最新特徵格式版本；模型檔記錄的版本不在 1..=這個值就拒絕載入。
/// 第 1 版：31 維。第 2 版（2026-11-07，只用手標訓練的研究模型）：31 維後面另接「手被佔住」
/// `OCC_COLS` 欄。第 3 版（2026-11-22，浅葱 asagi 用）：31 維後面另接「兩手現在在哪裡」`HANDPOS_COLS` 欄
/// （沒有「手被佔住」）。第 1 版模型的輸入不受影響。
pub const FEATURE_VERSION: u32 = 3;
const FEATURES: usize = 31;
/// 特徵 31 維＋V3 的手（接觸、滑行各 2 維：有沒有、左 −1／右 +1）。
const INPUTS: usize = FEATURES + 4;
/// 鏡像時 x 取負號的欄位：x、群重心 x、與前群 dx、終點 x、中點 x×2。
const X_COLS: [usize; 6] = [7, 17, 18, 20, 22, 24];
/// 群內由左到右的排名，鏡像時變成 1 − rank。
const RANK_COL: usize = 15;
/// 第 2 版特徵的「手被佔住」欄數（與 J:\MaiMotionML\hl\occ.py 逐項對應）：每顆落下時還沒放開的
/// 長押、滑行、Touch Hold 有幾個、在哪裡、多久後放開；自己是長音符時期間有多少別的音符；
/// 基座分給左手、右手的各在哪裡、離這顆多遠。
const OCC_COLS: usize = 14;
/// 「手被佔住」裡鏡像時 x 取負號的欄：佔住的平均 x、需要另一隻手的平均 x、左手 x、右手 x。
const OCC_X_NEG: [usize; 4] = [1, 5, 7, 10];
/// 基座分給左手／右手的佔住欄（有無、x、y、距離）：鏡像時兩組對調，純模型一律清成 0。
const OCC_L: [usize; 4] = [6, 7, 8, 12];
const OCC_R: [usize; 4] = [9, 10, 11, 13];
/// 第 3 版特徵的「兩手現在在哪裡」欄數（與 J:\MaiMotionML\hl\handpos.py 逐項對應，見 [`handpos_rows`]）。
/// 全部以「基座給這一步的那隻手／另一隻手」表示，左右鏡像不變。
const HANDPOS_COLS: usize = 17;
/// [`handpos_rows`] 把同一拍的動作併在一起看的時間差（秒）。
const HANDPOS_EPS: f64 = 0.002;

/// 內建模型。rurikon（瑠璃紺）是 ruri 的網路配 V4 權重，ayame（菖蒲，あやめ）是以 V4 基座重訓的分組架構
/// （2026-10-30 使用者選入 App；tokiwa、akane、ruri 收進前端的「顯示更多模型」）。
/// konruri（紺瑠璃）、shoubu（菖蒲，しょうぶ）是同樣兩個網路改配 V4.1 權重，不重訓
/// （2026-11-05 使用者定名並換成主卡；rurikon、ayame 收進「顯示更多模型」）。
/// yamabuki（山吹）是 TemotoAI-2：只用 79 首手標譜面從頭訓練的分組架構，配 V4.1
/// （2026-11-07 使用者定名並加進主卡；紺瑠璃、菖蒲仍是主卡，排在山吹下一排）。
/// entan（鉛丹）也是 TemotoAI-2：山吹的設定，訓練時另外加入影片自動辨識的 Touch／Slide 標籤
/// （每批五成視窗取自影片，研究 run r4_aug_ts_sh5），配 V4.1（2026-11-09 使用者定名，主卡放在山吹旁）。
/// asagi（浅葱）也是 TemotoAI-2：訓練池加上 2026-11-14 手標的 51 首（共 130 首）、影片的 Touch／Slide 標籤
/// （每批五成視窗），輸入用第 3 版特徵（多「兩手現在在哪裡」17 欄）
/// （2026-11-22 使用者定名並放進 App，當時配 V4.1，研究 run n51_aug_hp）。2026-11-23 使用者決定換成
/// 照 V4.3 的手重訓的版本（同樣的配方，研究 run n51_aug_hp_v43），模型檔附 V4.3 的權重。
/// moegi（萌黄）是 TemotoAI-3：浅葱原封不動跑完，再由看形狀的四個網路把整首一起選過一次
/// （2026-12-24 使用者定名；研究代號 α-1 的精簡版，只看浅葱、不看另外兩個底層模型）。
/// 模型檔只有第二段，第一段共用浅葱的檔案。
pub const MODEL_IDS: [&str; 11] = [
    "temoto-1-tokiwa",
    "temoto-1-akane",
    "temoto-1-ruri",
    "temoto-1-rurikon",
    "temoto-1-ayame",
    "temoto-1-konruri",
    "temoto-1-shoubu",
    "temoto-2-yamabuki",
    "temoto-2-entan",
    "temoto-2-asagi",
    "temoto-3-moegi",
];

/// 分組特徵的格式版本（分組架構的模型檔另外記錄）。
pub const GROUP_FEATURE_VERSION: u32 = 1;
/// 分組的種類：同鍵、階梯、兩顆、其他、含 Touch。
const GROUP_TYPES: usize = 5;
/// 每顆的分組特徵：在組內、種類、含星星、classify 規則、auto 規則、組內位置、是否第一顆、log(1+顆數)。
const G_COLS: usize = 1 + GROUP_TYPES + 1 + 3 + 4 + 3;
/// 每組的描述：種類、含星星、classify 規則、auto 規則、log(1+顆數)、組長、和前一組開頭的間隔。
const GD_COLS: usize = GROUP_TYPES + 1 + 3 + 4 + 3;
/// 打法固定時，單顆和打法不同的機率（和訓練相同）。
const PATTERN_EPS: f32 = 0.05;

struct Linear {
    w: Vec<f32>,
    b: Vec<f32>,
    inp: usize,
    out: usize,
}
impl Linear {
    fn apply(&self, x: &[f32], y: &mut [f32]) {
        for (o, out) in y.iter_mut().enumerate().take(self.out) {
            *out = self.b[o] + dot(&self.w[o * self.inp..(o + 1) * self.inp], x);
        }
    }
}

/// PyTorch GRU 單一方向：權重列依 r、z、n 排列。
struct GruDir {
    w_ih: Vec<f32>,
    w_hh: Vec<f32>,
    b_ih: Vec<f32>,
    b_hh: Vec<f32>,
    inp: usize,
}

struct Net {
    inp: Linear,
    /// 每層 [順向, 逆向]。
    layers: Vec<[GruDir; 2]>,
    /// 分組架構才有。
    group: Option<GroupLayers>,
    hid: Linear,
    head: Linear,
    h: usize,
}

/// 分組架構多出來的層：組的輸入、組與組之間的雙向 GRU、組的打法頭。
struct GroupLayers {
    gin: Linear,
    grnn: [GruDir; 2],
    pat_hid: Linear,
    pat_out: Linear,
    gh: usize,
}

pub struct TemotoModel {
    pub name: String,
    tuning: Option<&'static TuningV3>,
    /// 和 V3 的手不同時，模型的把握（較大那一邊的機率）要到這個值才改，不到就照 V3。
    /// 模型檔標頭的 `flipAt`，沒寫為 0.5。
    flip_at: f32,
    /// 基座（V3）的手是不是輸入：模型檔標頭 `input` 為 `"none"` 的純模型不看，那兩欄一律當成
    /// 「沒有」；這時每顆都照模型判斷（`flipAt` 0.5），基座只負責算動作與確認做得到。
    uses_base: bool,
    /// 第 2 版特徵：31 維後面另接「手被佔住」`OCC_COLS` 欄（在 V3 的手之前）。
    occ: bool,
    /// 第 3 版特徵：31 維後面另接「兩手現在在哪裡」`HANDPOS_COLS` 欄（在 V3 的手之前）。
    handpos: bool,
    /// 每顆的輸入維度：逐顆架構 `INPUTS`（第 2 版另加 `OCC_COLS`、第 3 版另加 `HANDPOS_COLS`），
    /// 分組架構再加 `G_COLS`。
    inputs: usize,
    /// 分組架構：推論視窗長度（訓練時的切段長度，視窗重疊一半）。逐顆架構為 None，整首一次跑完。
    window: Option<usize>,
    mu: Vec<f32>,
    sd: Vec<f32>,
    nets: Vec<Net>,
    /// 第二段：看整首的形狀、前後一起選（TemotoAI-3 才有）。
    shape: Option<ShapeModel>,
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut s = [0f32; 8];
    let chunks = a.len() / 8;
    for i in 0..chunks {
        for k in 0..8 {
            s[k] += a[i * 8 + k] * b[i * 8 + k];
        }
    }
    let mut t: f32 = s.iter().sum();
    for i in chunks * 8..a.len() {
        t += a[i] * b[i];
    }
    t
}

/// 好幾次推論的機率平均（照順序加，再除以次數）。
fn average(runs: &[Vec<[f32; 2]>]) -> Vec<[f32; 2]> {
    let n = runs.first().map_or(0, Vec::len);
    let per = runs.len() as f32;
    (0..n)
        .map(|j| {
            let mut sum = [0f32; 2];
            for o in runs {
                sum[0] += o[j][0];
                sum[1] += o[j][1];
            }
            [sum[0] / per, sum[1] / per]
        })
        .collect()
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// PyTorch 預設的 GELU（erf 版）。
fn gelu(x: f32) -> f32 {
    let x = x as f64;
    (0.5 * x * (1.0 + erf(x / std::f64::consts::SQRT_2))) as f32
}

/// erf：Numerical Recipes 的 erfc Chebyshev 逼近（誤差 < 1.2e-7），對 f32 推論足夠。
fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.5 * x.abs());
    let y = 1.0
        - t * (-x * x - 1.26551223
            + t * (1.00002368
                + t * (0.37409196
                    + t * (0.09678418
                        + t * (-0.18628806
                            + t * (0.27886807
                                + t * (-1.13520398
                                    + t * (1.48851587 + t * (-0.82215223 + t * 0.17087277)))))))))
            .exp();
    if x >= 0.0 {
        y
    } else {
        -y
    }
}

fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h >> 15) as u32) << 31;
    let exp = ((h >> 10) & 0x1f) as u32;
    let frac = (h & 0x3ff) as u32;
    let bits = if exp == 0 {
        if frac == 0 {
            sign
        } else {
            // 次正規數
            let mut e = 127 - 15 + 1;
            let mut f = frac;
            while f & 0x400 == 0 {
                f <<= 1;
                e -= 1;
            }
            sign | ((e as u32) << 23) | ((f & 0x3ff) << 13)
        }
    } else if exp == 0x1f {
        sign | 0x7f80_0000 | (frac << 13)
    } else {
        sign | ((exp + 127 - 15) << 23) | (frac << 13)
    };
    f32::from_bits(bits)
}

/// 拆開 `.temoto`：b"TEMOTO1\n"、u32 標頭長度、JSON 標頭、f16 權重。
fn open_file(bytes: &[u8]) -> Result<(serde_json::Value, Vec<f32>), String> {
    let magic = b"TEMOTO1\n";
    if bytes.len() < 12 || &bytes[..8] != magic {
        return Err("不是 Temoto 模型檔".into());
    }
    let len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let header = serde_json::from_slice(&bytes[12..12 + len])
        .map_err(|e| format!("模型標頭無法解析：{e}"))?;
    let weights = bytes[12 + len..]
        .chunks_exact(2)
        .map(|c| f16_to_f32(u16::from_le_bytes([c[0], c[1]])))
        .collect();
    Ok((header, weights))
}

/// 浅葱的模型檔：TemotoAI-2 浅葱本身，也是 TemotoAI-3 萌黄的第一段。
/// 兩處都會用到，寫成 const 執行檔裡會各放一份（多 5 MB），所以用 static。
static ASAGI_FILE: &[u8] = include_bytes!("../models/temoto-2-asagi.temoto");

impl TemotoModel {
    /// 讀 `.temoto`（格式見 `open_file`）。標頭 `arch` 為 `shape` 的檔案只有第二段，
    /// 第一段用標頭 `base` 指名的內建模型（目前只有浅葱）。
    pub fn load(bytes: &[u8]) -> Result<Self, String> {
        let (header, weights) = open_file(bytes)?;
        if header["arch"].as_str() == Some("shape") {
            return match header["base"].as_str() {
                Some("temoto-2-asagi") => Self::load(ASAGI_FILE)?.with_shape(bytes),
                other => Err(format!("不認得第一段模型：{other:?}")),
            };
        }
        let (occ, handpos) = match header["featureVersion"].as_u64() {
            Some(1) => (false, false),
            Some(2) => (true, false),
            Some(3) => (false, true),
            _ => {
                return Err(format!(
                    "模型需要第 {} 版特徵，這個版本支援到第 {FEATURE_VERSION} 版",
                    header["featureVersion"]
                ))
            }
        };
        let floats = |v: &serde_json::Value| -> Vec<f32> {
            v.as_array()
                .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect())
                .unwrap_or_default()
        };
        let h = header["hidden"].as_u64().unwrap_or(128) as usize;
        let layers = header["layers"].as_u64().unwrap_or(2) as usize;
        let grouped = match header["arch"].as_str().unwrap_or("note") {
            "note" => false,
            "group" => true,
            other => return Err(format!("不支援的模型架構：{other}")),
        };
        if grouped && header["groupFeatures"].as_u64() != Some(GROUP_FEATURE_VERSION as u64) {
            return Err(format!(
                "模型需要第 {} 版分組特徵，這個版本是第 {GROUP_FEATURE_VERSION} 版",
                header["groupFeatures"]
            ));
        }
        if handpos && header["input"].as_str() == Some("none") {
            return Err("第 3 版特徵是照基座的手算的，不能配不看基座的純模型".into());
        }
        let inputs = INPUTS
            + if occ { OCC_COLS } else { 0 }
            + if handpos { HANDPOS_COLS } else { 0 }
            + if grouped { G_COLS } else { 0 };
        let window = match header["window"].as_u64() {
            Some(w) if grouped && w >= 2 => Some(w as usize),
            None if !grouped => None,
            _ => return Err("分組模型需要 2 以上的推論視窗".into()),
        };
        let mut nets = vec![];
        for table in header["nets"].as_array().ok_or("模型沒有網路")? {
            let tensor = |name: &str| -> Result<(Vec<f32>, Vec<usize>), String> {
                let entry = &table[name];
                let start = entry[0].as_u64().ok_or(format!("缺少 {name}"))? as usize;
                let shape: Vec<usize> = entry[1]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x.as_u64().unwrap() as usize)
                    .collect();
                let size: usize = shape.iter().product();
                Ok((
                    weights
                        .get(start..start + size)
                        .ok_or("權重長度不符")?
                        .to_vec(),
                    shape,
                ))
            };
            let linear = |prefix: &str| -> Result<Linear, String> {
                let (w, shape) = tensor(&format!("{prefix}.weight"))?;
                let (b, _) = tensor(&format!("{prefix}.bias"))?;
                Ok(Linear {
                    w,
                    b,
                    out: shape[0],
                    inp: shape[1],
                })
            };
            let gru = |rnn: &str, layer: usize, reverse: bool| -> Result<GruDir, String> {
                let suffix = format!("l{layer}{}", if reverse { "_reverse" } else { "" });
                let (w_ih, shape) = tensor(&format!("{rnn}.weight_ih_{suffix}"))?;
                let (w_hh, _) = tensor(&format!("{rnn}.weight_hh_{suffix}"))?;
                let (b_ih, _) = tensor(&format!("{rnn}.bias_ih_{suffix}"))?;
                let (b_hh, _) = tensor(&format!("{rnn}.bias_hh_{suffix}"))?;
                Ok(GruDir {
                    w_ih,
                    w_hh,
                    b_ih,
                    b_hh,
                    inp: shape[1],
                })
            };
            let mut net_layers = vec![];
            for l in 0..layers {
                net_layers.push([gru("rnn", l, false)?, gru("rnn", l, true)?]);
            }
            let inp = linear("inp.0")?;
            if inp.inp != inputs {
                return Err(format!("模型輸入是 {} 維，程式產生 {inputs} 維", inp.inp));
            }
            let group = if grouped {
                Some(GroupLayers {
                    gin: linear("gin.0")?,
                    grnn: [gru("grnn", 0, false)?, gru("grnn", 0, true)?],
                    pat_hid: linear("pat.0")?,
                    pat_out: linear("pat.2")?,
                    gh: header["groupHidden"].as_u64().unwrap_or(64) as usize,
                })
            } else {
                None
            };
            nets.push(Net {
                inp,
                layers: net_layers,
                group,
                hid: linear("out.0")?,
                head: linear("out.3")?,
                h,
            });
        }
        let tuning = match &header["tuning"] {
            serde_json::Value::Null => None,
            t => Some(&*Box::leak(Box::new(
                serde_json::from_value::<TuningV3>(t.clone())
                    .map_err(|e| format!("模型的 V3 權重無法解析：{e}"))?,
            ))),
        };
        let (mu, sd) = (floats(&header["mu"]), floats(&header["sd"]));
        if mu.len() != inputs || sd.len() != inputs {
            return Err(format!("模型的正規化參數不是 {inputs} 維"));
        }
        Ok(Self {
            name: header["name"].as_str().unwrap_or("temoto").into(),
            tuning,
            flip_at: header["flipAt"].as_f64().map_or(0.5, |v| v as f32),
            uses_base: header["input"].as_str() != Some("none"),
            occ,
            handpos,
            inputs,
            window,
            mu,
            sd,
            nets,
            shape: None,
        })
    }

    /// 接上第二段（標頭 `arch` 為 `shape` 的模型檔）；名稱改用第二段的。
    pub fn with_shape(self, bytes: &[u8]) -> Result<Self, String> {
        let (header, weights) = open_file(bytes)?;
        if header["arch"].as_str() != Some("shape") {
            return Err("不是看形狀的模型檔".into());
        }
        Ok(Self {
            name: header["name"].as_str().unwrap_or("temoto").into(),
            shape: Some(ShapeModel::load(&header, &weights)?),
            ..self
        })
    }

    /// 內建模型（依 id 取得，第一次使用時解壓）。
    ///
    /// 改動門檻依四份真人標註的掃描決定：tokiwa 在 0.6 時合計多對最多，把握不到 0.6 的修改
    /// 改對與改錯差不多；akane 在 0.5 時最多。ruri（分組架構，基座 V3.2）沿用 0.5，
    /// rurikon、ayame（分組架構，基座 V4）與 konruri、shoubu（基座 V4.1）也是 0.5。
    ///
    /// konruri、shoubu 和 rurikon、ayame 共用模型檔，只把附帶的權重換成 V4.1（不另存一份網路）。
    /// yamabuki、entan（TemotoAI-2）的模型檔本身就附 V4.1 權重，asagi 附 V4.3 權重，門檻 0.5（研究評測時也沒寫 flipAt）。
    /// asagi 的模型檔是第 3 版特徵。moegi（TemotoAI-3）的模型檔只有第二段，第一段是 asagi 的檔案。
    pub fn builtin(id: &str) -> Option<&'static TemotoModel> {
        const RURIKON_FILE: &[u8] = include_bytes!("../models/temoto-1-rurikon.temoto");
        const AYAME_FILE: &[u8] = include_bytes!("../models/temoto-1-ayame.temoto");
        static TOKIWA: OnceLock<TemotoModel> = OnceLock::new();
        static AKANE: OnceLock<TemotoModel> = OnceLock::new();
        static RURI: OnceLock<TemotoModel> = OnceLock::new();
        static RURIKON: OnceLock<TemotoModel> = OnceLock::new();
        static AYAME: OnceLock<TemotoModel> = OnceLock::new();
        static KONRURI: OnceLock<TemotoModel> = OnceLock::new();
        static SHOUBU: OnceLock<TemotoModel> = OnceLock::new();
        static YAMABUKI: OnceLock<TemotoModel> = OnceLock::new();
        static ENTAN: OnceLock<TemotoModel> = OnceLock::new();
        static ASAGI: OnceLock<TemotoModel> = OnceLock::new();
        static MOEGI: OnceLock<TemotoModel> = OnceLock::new();
        match id {
            "temoto-1-tokiwa" => Some(TOKIWA.get_or_init(|| {
                Self {
                    flip_at: 0.6,
                    ..Self::load(include_bytes!("../models/temoto-1-tokiwa.temoto"))
                        .expect("內建模型 tokiwa")
                }
            })),
            "temoto-1-akane" => Some(AKANE.get_or_init(|| {
                Self::load(include_bytes!("../models/temoto-1-akane.temoto"))
                    .expect("內建模型 akane")
            })),
            "temoto-1-ruri" => Some(RURI.get_or_init(|| {
                Self::load(include_bytes!("../models/temoto-1-ruri.temoto")).expect("內建模型 ruri")
            })),
            "temoto-1-rurikon" => {
                Some(RURIKON.get_or_init(|| Self::load(RURIKON_FILE).expect("內建模型 rurikon")))
            }
            "temoto-1-ayame" => {
                Some(AYAME.get_or_init(|| Self::load(AYAME_FILE).expect("內建模型 ayame")))
            }
            "temoto-1-konruri" => Some(KONRURI.get_or_init(|| Self {
                name: id.into(),
                tuning: crate::scoring_v3::variant_tuning("v4.1"),
                ..Self::load(RURIKON_FILE).expect("內建模型 rurikon")
            })),
            "temoto-1-shoubu" => Some(SHOUBU.get_or_init(|| Self {
                name: id.into(),
                tuning: crate::scoring_v3::variant_tuning("v4.1"),
                ..Self::load(AYAME_FILE).expect("內建模型 ayame")
            })),
            "temoto-2-yamabuki" => Some(YAMABUKI.get_or_init(|| {
                Self::load(include_bytes!("../models/temoto-2-yamabuki.temoto"))
                    .expect("內建模型 yamabuki")
            })),
            "temoto-2-entan" => Some(ENTAN.get_or_init(|| {
                Self::load(include_bytes!("../models/temoto-2-entan.temoto"))
                    .expect("內建模型 entan")
            })),
            "temoto-2-asagi" => {
                Some(ASAGI.get_or_init(|| Self::load(ASAGI_FILE).expect("內建模型 asagi")))
            }
            "temoto-3-moegi" => Some(MOEGI.get_or_init(|| {
                Self::load(include_bytes!("../models/temoto-3-moegi.temoto"))
                    .expect("內建模型 moegi")
            })),
            _ => None,
        }
    }

    /// 分組架構：模型讀分組特徵，修正時有規則的自動分組整組套用。
    pub fn grouped(&self) -> bool {
        self.window.is_some()
    }

    pub fn tuning(&self) -> Option<&'static TuningV3> {
        self.tuning
    }

    /// 基座在提醒文字裡的名稱：附帶的權重和哪個 V3 變體相同就用它的名字（V3.1、V3.2、V4、V4.1、V4.3），
    /// 沒附權重是原始 V3，都對不上時只說「基座」。
    pub fn base_label(&self) -> String {
        let Some(tuning) = self.tuning else {
            return "V3".into();
        };
        let Ok(value) = serde_json::to_value(tuning) else {
            return "基座".into();
        };
        crate::scoring_v3::V3_VARIANTS
            .iter()
            .find(|id| {
                crate::scoring_v3::variant_tuning(id)
                    .and_then(|v| serde_json::to_value(v).ok())
                    .as_ref()
                    == Some(&value)
            })
            .map_or_else(|| "基座".into(), |id| id.to_uppercase())
    }

    pub fn flip_at(&self) -> f32 {
        self.flip_at
    }

    /// 第二段（TemotoAI-3 才有）。
    pub fn shape(&self) -> Option<&ShapeModel> {
        self.shape.as_ref()
    }

    /// 提醒文字的開頭：有第二段的（TemotoAI-3）寫 Temoto-3，TemotoAI-2（id 以 temoto-2- 開頭）寫 Temoto-2，
    /// 其餘（含研究用的模型檔）寫 Temoto-1。
    /// 前端認這個開頭把提醒拉到方案頁上方，標題另用介面名稱 TemotoAI-1／TemotoAI-2／TemotoAI-3。
    pub fn note_head(&self) -> &'static str {
        if self.shape.is_some() {
            "Temoto-3"
        } else if self.name.starts_with("temoto-2-") {
            "Temoto-2"
        } else {
            "Temoto-1"
        }
    }

    /// 每顆音符（依 `features` 的排序）用右手的機率：[接觸, 滑行]。各 seed × 左右鏡像平均。
    pub fn predict(&self, input: &Features) -> Vec<[f32; 2]> {
        average(&self.runs(input))
    }

    /// 同 [`predict`](Self::predict)，但每個 seed 分開（只平均左右鏡像），給第二段看各成員一不一致。
    pub fn predict_members(&self, input: &Features) -> Vec<Vec<[f32; 2]>> {
        self.runs(input).chunks_exact(2).map(average).collect()
    }

    /// 每個 seed 的正、鏡像各一次：[seed 0 正, seed 0 鏡像, seed 1 正, …]，鏡像的已換回原本的左右。
    /// 分組架構照訓練時切成重疊一半的視窗，每顆取離視窗中心最近的那一段。
    fn runs(&self, input: &Features) -> Vec<Vec<[f32; 2]>> {
        let n = input.x.len();
        if n == 0 {
            return vec![];
        }
        let normalized = [self.normalized(input, false), self.normalized(input, true)];
        let spans: Vec<(usize, usize)> = match self.window {
            Some(win) if n > win => (0..(n - win / 2).max(1))
                .step_by(win / 2)
                .map(|a| (a, (a + win).min(n)))
                .collect(),
            _ => vec![(0, n)],
        };
        let runs: Vec<(usize, usize, bool)> = (0..spans.len())
            .flat_map(|s| (0..self.nets.len()).flat_map(move |k| [(s, k, false), (s, k, true)]))
            .collect();
        let width = self.inputs;
        let outputs: Vec<Vec<[f32; 2]>> = std::thread::scope(|scope| {
            let handles: Vec<_> = runs
                .iter()
                .map(|&(s, k, flipped)| {
                    let (a, b) = spans[s];
                    let x = &normalized[usize::from(flipped)][a * width..b * width];
                    scope.spawn(move || {
                        let mut p = match self.window {
                            // 和訓練時一樣補零到整個視窗長度再跑：逐顆 GRU 的逆向會先經過補的零
                            Some(win) => {
                                let mut padded = vec![0f32; win * width];
                                padded[..x.len()].copy_from_slice(x);
                                let groups = WindowGroups::new(input, a, b);
                                self.nets[k].forward(&padded, width, Some(&groups))
                            }
                            None => self.nets[k].forward(x, width, None),
                        };
                        p.truncate(b - a);
                        p.into_iter()
                            .map(|[p, q]| if flipped { [1.0 - p, 1.0 - q] } else { [p, q] })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let per = 2 * self.nets.len();
        let mut out = vec![vec![[0f32; 2]; n]; per];
        let mut nearest = vec![f64::INFINITY; n];
        for (s, &(a, b)) in spans.iter().enumerate() {
            let center = (a + b) as f64 / 2.0;
            for j in a..b {
                let d = (j as f64 - center).abs();
                if d < nearest[j] {
                    nearest[j] = d;
                    for (out, o) in out.iter_mut().zip(&outputs[s * per..(s + 1) * per]) {
                        out[j] = o[j - a];
                    }
                }
            }
        }
        out
    }

    fn normalized(&self, input: &Features, flipped: bool) -> Vec<f32> {
        let enc = |v: i8| -> [f32; 2] {
            if v < 0 {
                [0.0, 0.0]
            } else {
                let v = if flipped { 1 - v } else { v };
                [1.0, 2.0 * v as f32 - 1.0]
            }
        };
        let mut out = Vec::with_capacity(input.x.len() * self.inputs);
        let mut r = vec![0f32; self.inputs];
        // 排列同訓練：31 維、（第 2 版）手被佔住或（第 3 版）兩手位置、V3 的手 4 維、（分組架構）分組特徵
        let base_at = FEATURES
            + if self.occ { OCC_COLS } else { 0 }
            + if self.handpos { HANDPOS_COLS } else { 0 };
        for (i, row) in input.x.iter().enumerate() {
            r[..FEATURES].copy_from_slice(row);
            if flipped {
                for c in X_COLS {
                    r[c] = -r[c];
                }
                r[RANK_COL] = 1.0 - r[RANK_COL];
            }
            if self.occ {
                let mut o = input.occ[i];
                if !self.uses_base {
                    for c in OCC_L.iter().chain(&OCC_R) {
                        o[*c] = 0.0;
                    }
                }
                if flipped {
                    for c in OCC_X_NEG {
                        o[c] = -o[c];
                    }
                    for (lc, rc) in OCC_L.iter().zip(OCC_R) {
                        o.swap(*lc, rc);
                    }
                }
                r[FEATURES..base_at].copy_from_slice(&o);
            }
            if self.handpos {
                // 以基座的手／另一隻手表示，鏡像不用改
                r[FEATURES..base_at].copy_from_slice(&input.handpos[i]);
            }
            let (hand, track) = if self.uses_base {
                (input.v3_hand[i], input.v3_track[i])
            } else {
                (-1, -1)
            };
            let [a, b] = enc(hand);
            let [c, d] = enc(track);
            r[base_at..base_at + 4].copy_from_slice(&[a, b, c, d]);
            // 分組特徵左右鏡像不變
            if self.inputs > base_at + 4 {
                r[base_at + 4..].copy_from_slice(&input.g[i]);
            }
            for (k, v) in r.iter().enumerate() {
                out.push((v - self.mu[k]) / self.sd[k]);
            }
        }
        out
    }
}

/// 視窗 [a, b) 裡的組（依組的編號排序）：組在視窗內的音符（視窗內的位置）與組的描述，
/// 以及每顆所在的組、在組內是第奇數顆還是偶數顆（交替打法用）。
struct WindowGroups {
    members: Vec<Vec<usize>>,
    desc: Vec<[f32; GD_COLS]>,
    note_group: Vec<Option<usize>>,
    odd: Vec<bool>,
}

impl WindowGroups {
    fn new(input: &Features, a: usize, b: usize) -> Self {
        let mut ids: Vec<usize> = input.gid[a..b].iter().flatten().copied().collect();
        ids.sort_unstable();
        ids.dedup();
        let local: HashMap<usize, usize> = ids.iter().enumerate().map(|(k, &g)| (g, k)).collect();
        let mut members = vec![vec![]; ids.len()];
        let note_group: Vec<Option<usize>> = (a..b)
            .map(|j| {
                input.gid[j].map(|g| {
                    let k = local[&g];
                    members[k].push(j - a);
                    k
                })
            })
            .collect();
        Self {
            members,
            desc: ids.iter().map(|&g| input.gdesc[g]).collect(),
            note_group,
            odd: (a..b).map(|j| input.gpos[j] % 2 == 1).collect(),
        }
    }
}

/// 雙向 GRU 一層：輸入 n × width，輸出 n × 2h（每列 [順向, 逆向]）。
fn bigru(dirs: &[GruDir; 2], seq: &[f32], n: usize, width: usize, h: usize) -> Vec<f32> {
    let mut next = vec![0f32; n * 2 * h];
    for (d, dir) in dirs.iter().enumerate() {
        // 先算所有時刻的輸入投影
        let mut proj = vec![0f32; n * 3 * h];
        for t in 0..n {
            let xt = &seq[t * width..(t + 1) * width];
            for o in 0..3 * h {
                proj[t * 3 * h + o] =
                    dir.b_ih[o] + dot(&dir.w_ih[o * dir.inp..(o + 1) * dir.inp], xt);
            }
        }
        let mut state = vec![0f32; h];
        let mut rec = vec![0f32; 3 * h];
        for step in 0..n {
            let t = if d == 0 { step } else { n - 1 - step };
            for (o, r) in rec.iter_mut().enumerate() {
                *r = dir.b_hh[o] + dot(&dir.w_hh[o * h..(o + 1) * h], &state);
            }
            let p = &proj[t * 3 * h..(t + 1) * 3 * h];
            for j in 0..h {
                let r = sigmoid(p[j] + rec[j]);
                let z = sigmoid(p[h + j] + rec[h + j]);
                let cand = (p[2 * h + j] + r * rec[2 * h + j]).tanh();
                state[j] = (1.0 - z) * cand + z * state[j];
            }
            next[t * 2 * h + d * h..t * 2 * h + (d + 1) * h].copy_from_slice(&state);
        }
    }
    next
}

impl GroupLayers {
    /// 每組：組內音符的 GRU 輸出取平均、接上組的描述 → 組與組之間的雙向 GRU。
    /// 回傳每組的狀態（G × 2gh）與五種打法的機率。
    fn forward(
        &self,
        seq: &[f32],
        width: usize,
        groups: &WindowGroups,
    ) -> (Vec<f32>, Vec<[f32; 5]>) {
        let count = groups.members.len();
        let gw = self.gin.out;
        let mut g = vec![0f32; count * gw];
        let mut row = vec![0f32; width + GD_COLS];
        for (k, members) in groups.members.iter().enumerate() {
            row.fill(0.0);
            for &j in members {
                for (c, v) in row[..width].iter_mut().enumerate() {
                    *v += seq[j * width + c];
                }
            }
            let cnt = members.len().max(1) as f32;
            for v in &mut row[..width] {
                *v /= cnt;
            }
            row[width..].copy_from_slice(&groups.desc[k]);
            let out = &mut g[k * gw..(k + 1) * gw];
            self.gin.apply(&row, out);
            for v in out.iter_mut() {
                *v = gelu(*v);
            }
        }
        let states = bigru(&self.grnn, &g, count, gw, self.gh);
        let sw = 2 * self.gh;
        let mut hidden = vec![0f32; self.pat_hid.out];
        let mut logits = [0f32; 5];
        let patterns = (0..count)
            .map(|k| {
                self.pat_hid
                    .apply(&states[k * sw..(k + 1) * sw], &mut hidden);
                for v in &mut hidden {
                    *v = gelu(*v);
                }
                self.pat_out.apply(&hidden, &mut logits);
                let top = logits.iter().cloned().fold(f32::MIN, f32::max);
                let e = logits.map(|l| (l - top).exp());
                let sum: f32 = e.iter().sum();
                e.map(|v| v / sum)
            })
            .collect();
        (states, patterns)
    }
}

/// 組內音符用右手的機率：對五種打法（全左、全右、左起交替、右起交替、自由）取邊際。
/// 固定打法時單顆仍有 `PATTERN_EPS` 的機率和打法不同；自由打法用逐顆頭的機率。
fn pattern_marginal(pattern: &[f32; 5], odd: bool, free: f32) -> f32 {
    let alt_left = if odd { 1.0 } else { 0.0 };
    let fixed = [0.0, 1.0, alt_left, 1.0 - alt_left];
    let mut m = pattern[4] * free;
    for (pi, v) in pattern.iter().zip(fixed) {
        m += pi * (v * (1.0 - 2.0 * PATTERN_EPS) + PATTERN_EPS);
    }
    m
}

impl Net {
    /// `x`：n 顆、每顆 `inputs` 維（已正規化）。分組架構另給這段的組（`groups`）。
    fn forward(&self, x: &[f32], inputs: usize, groups: Option<&WindowGroups>) -> Vec<[f32; 2]> {
        let n = x.len() / inputs;
        let h = self.h;
        // 輸入層
        let mut seq = vec![0f32; n * h];
        for t in 0..n {
            self.inp.apply(
                &x[t * inputs..(t + 1) * inputs],
                &mut seq[t * h..(t + 1) * h],
            );
            for v in &mut seq[t * h..(t + 1) * h] {
                *v = gelu(*v);
            }
        }
        let mut width = h;
        for layer in &self.layers {
            seq = bigru(layer, &seq, n, width, h);
            width = 2 * h;
        }
        // 分組架構：每顆接上所在組的狀態與「在組內」旗標（不在組內為 0），組內的手對打法取邊際
        let grouped = self
            .group
            .as_ref()
            .zip(groups)
            .map(|(layers, groups)| (layers.forward(&seq, width, groups), groups));
        let extra = self.group.as_ref().map_or(0, |g| 2 * g.gh + 1);
        let mut row = vec![0f32; width + extra];
        let mut hidden = vec![0f32; self.hid.out];
        let mut logits = [0f32; 2];
        (0..n)
            .map(|t| {
                row[..width].copy_from_slice(&seq[t * width..(t + 1) * width]);
                row[width..].fill(0.0);
                let mut pattern = None;
                if let Some(((states, patterns), groups)) = &grouped {
                    // 補零的列不在任何組裡
                    if let Some(k) = groups.note_group.get(t).copied().flatten() {
                        let sw = extra - 1;
                        row[width..width + sw].copy_from_slice(&states[k * sw..(k + 1) * sw]);
                        row[width + sw] = 1.0;
                        pattern = Some((&patterns[k], groups.odd[t]));
                    }
                }
                self.hid.apply(&row, &mut hidden);
                for v in &mut hidden {
                    *v = gelu(*v);
                }
                self.head.apply(&hidden, &mut logits);
                let free = sigmoid(logits[0]);
                let hand = match pattern {
                    Some((p, odd)) => pattern_marginal(p, odd, free),
                    None => free,
                };
                [hand, sigmoid(logits[1])]
            })
            .collect()
    }
}

/// 模型輸入：音符依（時間、x）排序後的特徵，以及 V3 給的手（−1 沒有、0 左、1 右）。
pub struct Features {
    /// 排序後第 i 顆對應的 chart.notes 索引。
    pub order: Vec<usize>,
    pub x: Vec<[f32; FEATURES]>,
    pub v3_hand: Vec<i8>,
    pub v3_track: Vec<i8>,
    /// 「手被佔住」（第 2 版特徵的模型才用，見 [`occ_rows`]）。
    pub occ: Vec<[f32; OCC_COLS]>,
    /// 「兩手現在在哪裡」（第 3 版特徵的模型才用，見 [`handpos_rows`]）。
    pub handpos: Vec<[f32; HANDPOS_COLS]>,
    /// 分組特徵（分組架構才用）：每顆的特徵、所在的組與組內序號，以及每組的描述。
    pub g: Vec<[f32; G_COLS]>,
    pub gid: Vec<Option<usize>>,
    pub gpos: Vec<usize>,
    pub gdesc: Vec<[f32; GD_COLS]>,
}

/// 分組的種類（與 g1/build_data.py 的 group_type 對應）：0 同鍵、1 階梯、2 兩顆、3 其他、4 含 Touch。
fn group_type(notes: &[&Note]) -> usize {
    let spec: Vec<(u8, bool)> = notes
        .iter()
        .map(|n| {
            let touch = n.touch_area.as_deref().is_some_and(|a| !a.is_empty());
            (n.button, touch)
        })
        .collect();
    group_kind(&spec)
}

/// 同 [`group_type`]，輸入每顆的（鍵位, 是不是 Touch）。
fn group_kind(spec: &[(u8, bool)]) -> usize {
    if spec.iter().any(|&(_, touch)| touch) {
        return 4;
    }
    let b: Vec<i32> = spec.iter().map(|&(button, _)| button as i32).collect();
    let steps: Vec<i32> = b.windows(2).map(|w| (w[1] - w[0]).rem_euclid(8)).collect();
    if b.iter().all(|&x| x == b[0]) {
        0
    } else if b.len() >= 3 && (steps.iter().all(|&s| s == 1) || steps.iter().all(|&s| s == 7)) {
        1
    } else if b.len() == 2 {
        2
    } else {
        3
    }
}

fn button_xy(b: u8) -> (f64, f64) {
    let a = std::f64::consts::FRAC_PI_2 - (b as f64 - 0.5) * std::f64::consts::FRAC_PI_4;
    (a.cos(), -a.sin())
}

fn lg(dt: f64) -> f64 {
    (dt.max(0.0) * 10.0).ln_1p()
}

/// 「手被佔住」特徵（第 2 版，與 J:\MaiMotionML\hl\occ.py 逐項對應；`notes` 是排序後的音符）。
///
/// 每顆音符落下的那一刻（前後各留 1 ms），還沒放開的長音符：長押、Touch Hold 從按下到放開，
/// Slide 從開始滑到滑完（拍星星到開始滑之間手是空的，不算）。欄位：
/// 0 個數 log(1+n)、1–2 此刻位置的平均（Slide 依進度取軌跡上的點）、3 最早放開的剩餘時間、
/// 4–5 自己是長音符時期間開始的其他音符數 log(1+n) 與平均 x、
/// 6–8／9–11 基座分給左手／右手的有無與平均位置、12／13 這顆離它們最近的距離。
/// 基座的手每個（音符, 部位）取第一筆指派；Slide 看滑行的手，沒有就看拍星星的手。
fn occ_rows(
    chart: &Chart,
    notes: &[&Note],
    paths: &HashMap<&str, &SlidePath>,
    solution: Option<&Solution>,
) -> Vec<[f32; OCC_COLS]> {
    let mut first: HashMap<(&str, &str), i8> = HashMap::new();
    if let Some(s) = solution {
        for a in &s.assignments {
            first
                .entry((a.note_id.as_str(), a.part.as_str()))
                .or_insert(if a.hand == Hand::R { 1 } else { 0 });
        }
    }
    let base_hand = |n: &Note| -> i8 {
        let get = |part: &str| first.get(&(n.id.as_str(), part)).copied();
        let main = if n.kind == "slide" {
            "slide"
        } else {
            "contact"
        };
        get(main).or(get("head")).unwrap_or(-1)
    };
    let or_t = |v: Option<f64>, t: f64| v.filter(|v| *v != 0.0).unwrap_or(t);
    let start_of = |n: &Note| {
        if n.kind == "slide" {
            or_t(n.motion_start, n.time_seconds)
        } else {
            n.time_seconds
        }
    };
    let end_of = |n: &Note| {
        if n.kind == "slide" {
            or_t(n.motion_end, n.time_seconds)
        } else if n.end_seconds != 0.0 {
            n.end_seconds
        } else {
            n.time_seconds
        }
    };
    let pos_at = |n: &Note, t: f64| -> (f64, f64) {
        if n.kind == "slide" {
            if let Some(p) = n.path_id.as_deref().and_then(|id| paths.get(id)) {
                let s = &p.samples;
                let (ms, me) = (
                    or_t(n.motion_start, n.time_seconds),
                    or_t(n.motion_end, n.time_seconds),
                );
                if !s.is_empty() && me > ms {
                    let q = ((t - ms) / (me - ms)).clamp(0.0, 1.0);
                    // Python 的 round 是四捨六入五成雙
                    let k = (q * (s.len() - 1) as f64).round_ties_even() as usize;
                    return (s[k].x, s[k].y);
                }
            }
        }
        (n.position.x, n.position.y)
    };
    let is_long = |n: &Note| {
        matches!(n.kind.as_str(), "hold" | "slide" | "touchHold") && end_of(n) > start_of(n) + 0.01
    };
    let longs: Vec<&Note> = chart.notes.iter().filter(|n| is_long(n)).collect();
    let mean = |v: &[(f64, f64)]| {
        let k = v.len() as f64;
        (
            v.iter().map(|p| p.0).sum::<f64>() / k,
            v.iter().map(|p| p.1).sum::<f64>() / k,
        )
    };
    notes
        .iter()
        .map(|&n| {
            let t = n.time_seconds;
            let mut row = [0f32; OCC_COLS];
            let occ: Vec<&Note> = longs
                .iter()
                .copied()
                .filter(|&m| {
                    !std::ptr::eq(m, n) && start_of(m) < t - 0.001 && end_of(m) > t + 0.001
                })
                .collect();
            if !occ.is_empty() {
                let ps: Vec<(f64, f64)> = occ.iter().map(|m| pos_at(m, t)).collect();
                let (mx, my) = mean(&ps);
                row[0] = (occ.len() as f64).ln_1p() as f32;
                row[1] = mx as f32;
                row[2] = my as f32;
                row[3] = lg(occ.iter().map(|m| end_of(m)).fold(f64::INFINITY, f64::min) - t) as f32;
                let (x, y) = (n.position.x, n.position.y);
                for (hand, at, dist) in [(0i8, 6, 12), (1, 9, 13)] {
                    let hp: Vec<(f64, f64)> = occ
                        .iter()
                        .zip(&ps)
                        .filter(|(m, _)| base_hand(m) == hand)
                        .map(|(_, p)| *p)
                        .collect();
                    if !hp.is_empty() {
                        let (hx, hy) = mean(&hp);
                        row[at] = 1.0;
                        row[at + 1] = hx as f32;
                        row[at + 2] = hy as f32;
                        row[dist] =
                            hp.iter()
                                .map(|p| (p.0 - x).hypot(p.1 - y))
                                .fold(f64::INFINITY, f64::min) as f32;
                    }
                }
            }
            if is_long(n) {
                let (a, b) = (start_of(n), end_of(n));
                let busy: Vec<f64> = chart
                    .notes
                    .iter()
                    .filter(|m| a + 0.001 < m.time_seconds && m.time_seconds < b - 0.001)
                    .map(|m| m.position.x)
                    .collect();
                row[4] = (busy.len() as f64).ln_1p() as f32;
                if !busy.is_empty() {
                    row[5] = (busy.iter().sum::<f64>() / busy.len() as f64) as f32;
                }
            }
            row
        })
        .collect()
}

/// 「兩手現在在哪裡」特徵（第 3 版，與 J:\MaiMotionML\hl\handpos.py 逐項對應；`notes` 是排序後的音符，
/// `hand`／`track` 是基座給每顆接觸、滑行的手：−1 沒有、0 左、1 右）。
///
/// 照基座的手依時間走：接觸在判定時間、滑行在開始滑的時間，相差 `HANDPOS_EPS` 內算同一拍，
/// 同一拍的動作都用這一拍之前的狀態算，算完才更新。每隻手記停在哪裡（接觸＝音符位置，滑行＝終點鍵，
/// 取 key 最後一段裡最後一個 1–8 的數字）、什麼時候空下來（長押、Touch Hold 到放開，滑行到滑完）、
/// 上一個動作是不是滑行（停在哪）。欄位（h＝基座給這一步的手，o＝另一隻手）：
/// 接觸：0 有基座的手、1 h 離這顆多遠、2 o 離這顆多遠、3 兩者相減、4 兩手位置都已知、
/// 5／6 h／o 閒了多久（秒，0–2，沒用過＝2）、7 這顆在 h 那一邊 +1／另一邊 −1（|x| < 0.2 為 0）、
/// 8 同一個位置 1 秒內上一次是 h +1／o −1、9 距離上一次多久、
/// 10 同一拍只有兩顆接觸而且兩手各一顆：照基座分的移動距離 − 對調後的移動距離、
/// 11 同上：基座的分法左手在左 +1／顛倒 −1（兩顆 x 相差不到 0.2 為 0）。
/// 滑行：12 有基座的滑行手、13 星星頭和滑行同一隻手 +1／不同 −1、14／15 滑行那隻手／另一隻手離起點多遠、
/// 16 滑行那隻手上一個動作是滑到這個起點 +1／另一隻手上一個動作滑到這裡 −1。
fn handpos_rows(notes: &[&Note], hand: &[i8], track: &[i8]) -> Vec<[f32; HANDPOS_COLS]> {
    let mut rows = vec![[0f32; HANDPOS_COLS]; notes.len()];
    // (時間, 0 接觸／1 滑行, 第幾顆)
    let mut events: Vec<(f64, u8, usize)> = vec![];
    for (i, n) in notes.iter().enumerate() {
        if hand[i] >= 0 {
            events.push((n.time_seconds, 0, i));
        }
        if track[i] >= 0 {
            events.push((n.motion_start.unwrap_or(n.time_seconds), 1, i));
        }
    }
    events.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap()
            .then(a.1.cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    let xy = |n: &Note| (n.position.x, n.position.y);
    let dist = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
    let place = |n: &Note| -> String {
        let mut s = n.touch_area.clone().unwrap_or_default();
        if n.button != 0 {
            s.push_str(&n.button.to_string());
        }
        s
    };
    let slide_end = |n: &Note| -> (f64, f64) {
        let shape = n.key.rsplit('|').next().unwrap_or("");
        match shape.chars().rev().find(|c| ('1'..='8').contains(c)) {
            Some(c) => {
                let a = (-67.5 + 45.0 * (c as u8 - b'1') as f64).to_radians();
                (a.cos(), a.sin())
            }
            None => xy(n),
        }
    };
    let nonzero = |v: f64| if v != 0.0 { Some(v) } else { None };
    let mut pos: [Option<(f64, f64)>; 2] = [None, None];
    let mut free: [Option<f64>; 2] = [None, None];
    let mut last_track: [Option<(f64, f64)>; 2] = [None, None];
    let mut last_key: HashMap<String, (f64, usize)> = HashMap::new();
    let mut a = 0;
    while a < events.len() {
        let t = events[a].0;
        let mut b = a;
        while b < events.len() && events[b].0 - t <= HANDPOS_EPS {
            b += 1;
        }
        let slot = &events[a..b];
        let contacts: Vec<usize> = slot.iter().filter(|e| e.1 == 0).map(|e| e.2).collect();
        for &(_, part, i) in slot {
            let n = notes[i];
            let at = xy(n);
            let row = &mut rows[i];
            if part == 0 {
                let h = hand[i] as usize;
                let o = 1 - h;
                row[0] = 1.0;
                if let (Some(ph), Some(po)) = (pos[h], pos[o]) {
                    let (d1, d2) = (dist(ph, at), dist(po, at));
                    row[1] = d1 as f32;
                    row[2] = d2 as f32;
                    row[3] = (d1 - d2) as f32;
                    row[4] = 1.0;
                }
                let idle = |f: Option<f64>| f.map_or(2.0, |f| (t - f).clamp(0.0, 2.0)) as f32;
                row[5] = idle(free[h]);
                row[6] = idle(free[o]);
                if at.0.abs() >= 0.2 {
                    row[7] = if (at.0 > 0.0) == (h == 1) { 1.0 } else { -1.0 };
                }
                if let Some(&(pt, ph)) = last_key.get(&place(n)) {
                    if t - pt > HANDPOS_EPS && t - pt <= 1.0 {
                        row[8] = if ph == h { 1.0 } else { -1.0 };
                        row[9] = (t - pt) as f32;
                    }
                }
                let others: Vec<usize> = contacts
                    .iter()
                    .copied()
                    .filter(|&j| j != i && hand[j] as usize == o)
                    .collect();
                if contacts.len() == 2 && others.len() == 1 {
                    let other = xy(notes[others[0]]);
                    if let (Some(ph), Some(po)) = (pos[h], pos[o]) {
                        row[10] = ((dist(ph, at) + dist(po, other))
                            - (dist(ph, other) + dist(po, at)))
                            as f32;
                    }
                    let dx = at.0 - other.0;
                    if dx.abs() >= 0.2 {
                        row[11] = if (dx > 0.0) == (h == 1) { 1.0 } else { -1.0 };
                    }
                }
            } else {
                let h = track[i] as usize;
                let o = 1 - h;
                row[12] = 1.0;
                if hand[i] >= 0 {
                    row[13] = if hand[i] as usize == h { 1.0 } else { -1.0 };
                }
                if let (Some(ph), Some(po)) = (pos[h], pos[o]) {
                    row[14] = dist(ph, at) as f32;
                    row[15] = dist(po, at) as f32;
                }
                if last_track[h].is_some_and(|p| dist(p, at) < 0.1) {
                    row[16] = 1.0;
                } else if last_track[o].is_some_and(|p| dist(p, at) < 0.1) {
                    row[16] = -1.0;
                }
            }
        }
        for &(_, part, i) in slot {
            let n = notes[i];
            if part == 0 {
                let h = hand[i] as usize;
                pos[h] = Some(xy(n));
                free[h] = Some(if n.kind == "slide" {
                    t
                } else {
                    nonzero(n.end_seconds).unwrap_or(t)
                });
                last_key.insert(place(n), (t, h));
                last_track[h] = None;
            } else {
                let h = track[i] as usize;
                pos[h] = Some(slide_end(n));
                free[h] = Some(
                    n.motion_end
                        .and_then(nonzero)
                        .or(nonzero(n.end_seconds))
                        .unwrap_or(t),
                );
                last_track[h] = pos[h];
            }
        }
        a = b;
    }
    rows
}

/// 與 build_data.py 的 song_features 逐項對應。
pub fn features(chart: &Chart, solution: Option<&Solution>) -> Features {
    let mut order: Vec<usize> = (0..chart.notes.len()).collect();
    order.sort_by(|&a, &b| {
        let (na, nb) = (&chart.notes[a], &chart.notes[b]);
        na.time_seconds
            .partial_cmp(&nb.time_seconds)
            .unwrap()
            .then(na.position.x.partial_cmp(&nb.position.x).unwrap())
    });
    let notes: Vec<&Note> = order.iter().map(|&i| &chart.notes[i]).collect();
    let paths: HashMap<&str, &SlidePath> = chart.paths.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut v3: HashMap<&str, HashMap<&str, i8>> = HashMap::new();
    if let Some(s) = solution {
        for a in &s.assignments {
            v3.entry(a.note_id.as_str())
                .or_default()
                .insert(a.part.as_str(), if a.hand == Hand::R { 1 } else { 0 });
        }
    }
    let mut bxy: HashMap<u8, (f64, f64)> = HashMap::new();
    for n in &notes {
        if n.button != 0 {
            bxy.entry(n.button).or_insert((n.position.x, n.position.y));
        }
    }
    for b in 1..=8 {
        bxy.entry(b).or_insert(button_xy(b));
    }
    // 同時（±1 ms，與前一顆比）分組
    let mut groups = vec![];
    let mut gid: i64 = -1;
    let mut last: Option<f64> = None;
    for n in &notes {
        let t = n.time_seconds;
        if last.is_none_or(|l| t - l > 0.001) {
            gid += 1;
        }
        groups.push(gid as usize);
        last = Some(t);
    }
    let gcount = groups.last().map_or(0, |g| g + 1);
    let mut members: Vec<Vec<usize>> = vec![vec![]; gcount];
    for (j, &g) in groups.iter().enumerate() {
        members[g].push(j);
    }
    let gtime: Vec<f64> = members.iter().map(|m| notes[m[0]].time_seconds).collect();
    let centroid = |m: &Vec<usize>, f: fn(&Note) -> f64| {
        m.iter().map(|&j| f(notes[j])).sum::<f64>() / m.len() as f64
    };
    let gcx: Vec<f64> = members
        .iter()
        .map(|m| centroid(m, |n| n.position.x))
        .collect();
    let gcy: Vec<f64> = members
        .iter()
        .map(|m| centroid(m, |n| n.position.y))
        .collect();

    let mut out = Features {
        order: order.clone(),
        x: vec![],
        v3_hand: vec![],
        v3_track: vec![],
        occ: occ_rows(chart, &notes, &paths, solution),
        handpos: vec![],
        g: vec![[0.0; G_COLS]; notes.len()],
        gid: vec![None; notes.len()],
        gpos: vec![0; notes.len()],
        gdesc: vec![],
    };
    let mut last_by_btn: HashMap<u8, f64> = HashMap::new();
    let kinds = ["tap", "hold", "touch", "touchHold", "slide"];
    for (i, n) in notes.iter().enumerate() {
        let t = n.time_seconds;
        let (x, y) = (n.position.x, n.position.y);
        let g = groups[i];
        let m = &members[g];
        let mx: Vec<f64> = m.iter().map(|&j| notes[j].position.x).collect();
        let rank = if m.len() > 1 {
            let mut sorted = mx.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
            sorted.iter().position(|v| *v == x).unwrap() as f64 / (m.len() - 1) as f64
        } else {
            0.5
        };
        let dtp = if g > 0 { t - gtime[g - 1] } else { 5.0 };
        let dtn = if g + 1 < gcount {
            gtime[g + 1] - t
        } else {
            5.0
        };
        let (pcx, pcy) = if g > 0 {
            (gcx[g - 1], gcy[g - 1])
        } else {
            (0.0, 0.0)
        };
        let btn = n.button;
        let same_key_dt = if btn != 0 {
            last_by_btn.get(&btn).map_or(5.0, |l| t - l)
        } else {
            5.0
        };
        if btn != 0 {
            last_by_btn.insert(btn, t);
        }
        let end = if n.end_seconds != 0.0 {
            n.end_seconds
        } else {
            t
        };
        let dur = end - t;
        let is_slide = n.kind == "slide";
        let (mut ex, mut ey) = (0.0, 0.0);
        let mut mid = [0.0; 4];
        let (mut slen, mut sdur, mut sdelay) = (0.0, 0.0, 0.0);
        if is_slide {
            if let Some(p) = n.path_id.as_deref().and_then(|id| paths.get(id)) {
                if p.end_button != 0 {
                    (ex, ey) = bxy.get(&p.end_button).copied().unwrap_or((0.0, 0.0));
                }
                let s = &p.samples;
                if !s.is_empty() {
                    (ex, ey) = (s[s.len() - 1].x, s[s.len() - 1].y);
                    let (a1, a2) = (&s[s.len() / 3], &s[2 * s.len() / 3]);
                    mid = [a1.x, a1.y, a2.x, a2.y];
                    slen = s
                        .windows(2)
                        .map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y))
                        .sum();
                }
                let or_t = |v: Option<f64>| v.filter(|v| *v != 0.0).unwrap_or(t);
                let (ms, me) = (or_t(n.motion_start), or_t(n.motion_end));
                sdelay = ms - t;
                sdur = me - ms;
            }
        }
        let span = if m.len() > 1 {
            mx.iter().cloned().fold(f64::MIN, f64::max)
                - mx.iter().cloned().fold(f64::MAX, f64::min)
        } else {
            0.0
        };
        let mut f: Vec<f64> = kinds
            .iter()
            .map(|k| if n.kind == *k { 1.0 } else { 0.0 })
            .collect();
        f.extend([
            if n.has_head { 1.0 } else { 0.0 },
            if n.touch_area.as_deref().is_some_and(|a| !a.is_empty()) {
                1.0
            } else {
                0.0
            },
            x,
            y,
            x.hypot(y),
            lg(dtp),
            lg(dtn),
            lg(same_key_dt),
            lg(dur),
            m.len() as f64,
            rank,
            span,
            mx.iter().sum::<f64>() / mx.len() as f64,
            x - pcx,
            y - pcy,
            ex,
            ey,
            mid[0],
            mid[1],
            mid[2],
            mid[3],
            slen,
            lg(sdelay),
            lg(sdur),
            if n.modifiers.break_note { 1.0 } else { 0.0 },
            if n.modifiers.ex { 1.0 } else { 0.0 },
        ]);
        let mut row = [0f32; FEATURES];
        for (k, v) in f.iter().enumerate() {
            row[k] = *v as f32;
        }
        out.x.push(row);
        let a = v3.get(n.id.as_str());
        out.v3_hand.push(
            a.and_then(|a| a.get("contact").or(a.get("head")).copied())
                .unwrap_or(-1),
        );
        out.v3_track
            .push(a.and_then(|a| a.get("slide").copied()).unwrap_or(-1));
    }
    out.handpos = handpos_rows(&notes, &out.v3_hand, &out.v3_track);
    // 分組特徵（與 g1/build_data.py 的 build 逐項對應）：自動分組依序編號；
    // 和前面的組重疊、或譜面上不到兩顆的組略過。
    let pos: HashMap<&str, usize> = notes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.key.as_str(), i))
        .collect();
    let mut prev_start: Option<f64> = None;
    for (members, rule, auto) in solver::auto_group_info(chart) {
        let idx: Vec<usize> = members
            .iter()
            .filter_map(|n| pos.get(n.key.as_str()).copied())
            .collect();
        if idx.len() < 2 || idx.iter().any(|&i| out.gid[i].is_some()) {
            continue;
        }
        let size = idx.len();
        let (t0, t1) = (
            members[0].time_seconds,
            members[members.len() - 1].time_seconds,
        );
        let gap = prev_start.map_or(5.0, |p| t0 - p);
        prev_start = Some(t0);
        let mut desc = [0f32; GD_COLS];
        desc[group_type(&members)] = 1.0;
        if members.iter().any(|n| n.kind == "slide") {
            desc[GROUP_TYPES] = 1.0;
        }
        if rule < 3 {
            desc[GROUP_TYPES + 1 + rule as usize] = 1.0;
        }
        desc[GROUP_TYPES + 4 + auto.filter(|a| *a < 3).map_or(3, usize::from)] = 1.0;
        let log_size = (size as f64).ln_1p() as f32;
        desc[GD_COLS - 3] = log_size;
        desc[GD_COLS - 2] = lg(t1 - t0) as f32;
        desc[GD_COLS - 1] = lg(gap) as f32;
        let g = out.gdesc.len();
        out.gdesc.push(desc);
        for (k, &i) in idx.iter().enumerate() {
            out.gid[i] = Some(g);
            out.gpos[i] = k;
            let row = &mut out.g[i];
            row[0] = 1.0;
            row[1..G_COLS - 3].copy_from_slice(&desc[..GD_COLS - 3]);
            row[G_COLS - 3] = (k as f64 / (size - 1) as f64) as f32;
            row[G_COLS - 2] = if k == 0 { 1.0 } else { 0.0 };
            row[G_COLS - 1] = log_size;
        }
    }
    out
}

/// 一條模型給的手部限制。
#[derive(Clone)]
struct Constraint {
    note_id: String,
    time: f64,
    track: bool,
    hand: Hand,
    /// 和 V3 的手不同（真正的修正）。
    flipped: bool,
    active: bool,
}

fn build_rules(constraints: &[Constraint]) -> HandRules {
    let mut rules = HandRules {
        follow_swaps: true,
        ..HandRules::default()
    };
    for k in constraints.iter().filter(|k| k.active) {
        if k.track {
            rules
                .track
                .insert(k.note_id.clone(), vec![(f64::NEG_INFINITY, k.hand)]);
        } else {
            rules.contact.insert(k.note_id.clone(), k.hand);
        }
    }
    rules
}

/// 模型給的手（`p` 是用右手的機率，`v3` 是 V3 的手：1 右、0 左）：和 V3 不同時，
/// 把握（較大那一邊的機率）要到 `flip_at` 才改，不到就照 V3。
fn chosen_hand(p: f32, v3: i8, flip_at: f32) -> Hand {
    let model = if p > 0.5 { Hand::R } else { Hand::L };
    let v3 = if v3 == 1 { Hand::R } else { Hand::L };
    if model != v3 && p.max(1.0 - p) < flip_at {
        v3
    } else {
        model
    }
}

/// 整組的手：在符合規則的打法（`rule` 0 同手：全右／全左；1 交替：右起／左起；
/// 2 兩者皆可：四種都算）與 V3 原本的手之間，取模型機率（對數）總和最大的；
/// 沒有打法比 V3 好就照 V3。`p` 是每顆用右手的機率，`v3` 是 V3 的手（true 右）。
fn group_choice(p: &[f32], v3: &[bool], rule: u8) -> Vec<bool> {
    let n = p.len();
    let score = |hands: &[bool]| {
        p.iter()
            .zip(hands)
            .map(|(&p, &right)| {
                let p = (p as f64).clamp(1e-4, 1.0 - 1e-4);
                if right {
                    p.ln()
                } else {
                    (1.0 - p).ln()
                }
            })
            .sum::<f64>()
    };
    let mut candidates: Vec<Vec<bool>> = vec![];
    if rule != 1 {
        candidates.push(vec![true; n]);
        candidates.push(vec![false; n]);
    }
    if rule != 0 {
        candidates.push((0..n).map(|k| k % 2 == 0).collect());
        candidates.push((0..n).map(|k| k % 2 == 1).collect());
    }
    let base = score(v3);
    candidates
        .into_iter()
        .map(|c| (score(&c), c))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .filter(|(s, _)| *s > base)
        .map(|(_, c)| c)
        .unwrap_or_else(|| v3.to_vec())
}

/// 分組架構：有規則的自動分組整組決定接觸手（取代組內逐顆的修正）。
/// 含 Touch 的組不整組套用，照逐顆修正（研究時在開發集上選定的設定）。
fn apply_whole_groups(
    chart: &Chart,
    input: &Features,
    probs: &[[f32; 2]],
    constraints: &mut [Constraint],
) {
    let pos: HashMap<&str, usize> = input
        .order
        .iter()
        .enumerate()
        .map(|(i, &ni)| (chart.notes[ni].id.as_str(), i))
        .collect();
    for (notes, rule) in solver::rule_groups(chart) {
        if notes.iter().any(|n| n.touch_area.is_some()) {
            continue;
        }
        let idx: Vec<usize> = notes
            .iter()
            .filter_map(|n| pos.get(n.id.as_str()).copied())
            .filter(|&i| input.v3_hand[i] >= 0)
            .collect();
        if idx.len() != notes.len() || idx.len() < 2 {
            continue;
        }
        let p: Vec<f32> = idx.iter().map(|&i| probs[i][0]).collect();
        let v3: Vec<bool> = idx.iter().map(|&i| input.v3_hand[i] == 1).collect();
        for (&i, right) in idx.iter().zip(group_choice(&p, &v3, rule)) {
            let id = &chart.notes[input.order[i]].id;
            if let Some(k) = constraints
                .iter_mut()
                .find(|k| !k.track && &k.note_id == id)
            {
                k.hand = if right { Hand::R } else { Hand::L };
                k.flipped = right != (input.v3_hand[i] == 1);
            }
        }
    }
}

/// 放寬次數上限：每次在走不下去的時刻附近拿掉一些限制。純模型每顆都照模型、和基座不同的
/// 地方多很多，24 次常不夠用而整首退回基座，所以給 96 次。
const MAX_RELAX: usize = 24;
const MAX_RELAX_PURE: usize = 96;

/// Temoto 求解：V3（或模型附帶的權重）→ 模型修正 → 照修正後的手重新求解。
/// 照修正走不下去時，在卡住的時刻附近逐步拿掉限制（先拿掉修正的，再拿掉全部）再試；
/// 仍不行就回傳基座的結果並加註。提醒文字裡的基座名稱照模型附帶的權重（`base_label`）。
///
/// 有第二段的模型（TemotoAI-3）接著看整首的形狀，把要換的手改進第一段走得通的那份限制，再重新求解
/// 一次；走不下去就用第一段的結果。第一段整份走不下去時，第二段從基座的手開始改。
pub fn solve(
    chart: &Chart,
    c: &SolverConfig,
    model: &TemotoModel,
) -> Result<Vec<Solution>, Diagnostic> {
    solve_with_outlook(chart, c, model, false).map(|(solutions, _)| solutions)
}

/// 同 [`solve`]，但基座本身走不下去時用部分解（solver::solve_partial）：基座略過的音符，
/// 照修正後的手重解時一樣略過，修正照常套在其餘音符上。
pub fn solve_partial(
    chart: &Chart,
    c: &SolverConfig,
    model: &TemotoModel,
) -> Result<Vec<Solution>, Diagnostic> {
    solve_with_outlook(chart, c, model, true).map(|(solutions, _)| solutions)
}

/// 同 [`solve`]（`partial` 時同 [`solve_partial`]），有第二段的模型另外回傳每一步的分數，
/// 給標注頁的「動態預填」用。
pub fn solve_with_outlook(
    chart: &Chart,
    c: &SolverConfig,
    model: &TemotoModel,
    partial: bool,
) -> Result<(Vec<Solution>, Option<HandOutlook>), Diagnostic> {
    let base_name = model.base_label();
    let head = model.note_head();
    let run = || -> Result<(Vec<Solution>, Option<HandOutlook>), Diagnostic> {
        let solve_base = || {
            if partial {
                solver::solve_partial(chart, c)
            } else {
                solver::solve(chart, c)
            }
        };
        let mut base = solver::without_easing_swaps(solve_base)?;
        let Some(top) = base.first() else {
            return Ok((base, None));
        };
        // 基座略過的音符照樣略過；基座放寬接法才走得通的地方，照修正後的手重解時也放寬。
        let given = Given {
            skip: top.skipped.clone(),
            rescue: top.rescued.clone(),
        };
        let input = features(chart, Some(top));
        let runs = model.runs(&input);
        let mut constraints = model_constraints(chart, model, top, &input, &average(&runs));
        // 跟著別條一起畫的 Slide 沒有自己的手，由帶頭的那條決定
        let led = solver::led_slides(chart, c);
        constraints.retain(|k| !k.track || !led.contains(&k.note_id));
        // 做不到的修正要拿掉再試，兩段加起來常要重解好幾十次
        let mut retrying = solver::Retrying::new(chart, c);
        let mut solved = resolve(&mut retrying, model, constraints.clone(), &given);
        let mut undone = None;
        let mut outlook = None;
        if let Some(shape) = &model.shape {
            // 第一段已經確定做不到的不再試一遍：每一處都要把放寬的退路全部走過，很花時間
            let (before, constraints) = match &solved {
                Some(first) => (&first.solutions[0], first.constraints.clone()),
                None => (top, back_to_base(constraints)),
            };
            let members: Vec<_> = runs.chunks_exact(2).map(average).collect();
            let picture = ShapeInput::new(chart, before, &input.order, &members);
            let cancel = solver::current_cancel();
            let Some(scores) = shape.scores(&picture, cancel.as_deref()) else {
                return Err(Diagnostic::plain("cancelled", "分析已取消".into()));
            };
            outlook = Some(shape.outlook(chart, &picture, &scores));
            let changes = shape.changes(&picture, &scores);
            if !changes.is_empty() {
                let constraints = switch_hands(chart, constraints, &picture, &changes);
                match resolve(&mut retrying, model, constraints, &given) {
                    Some(again) => solved = Some(again),
                    None => undone = Some(changes.len()),
                }
            }
        }
        let Some(Resolved {
            mut solutions,
            constraints,
        }) = solved
        else {
            // 給模型看的基座碰頭時不互換；要拿來當結果的和單獨用基座時一樣
            base = solve_base().unwrap_or(base);
            for s in &mut base {
                s.warnings.insert(
                    0,
                    format!("{head} 的修正在這份譜面走不下去，改用 {base_name} 的結果。"),
                );
            }
            return Ok((base, outlook));
        };
        let count = |active: bool| {
            constraints
                .iter()
                .filter(|k| k.active == active && k.flipped)
                .count()
        };
        let note = match (count(true), count(false)) {
            (0, 0) => format!("{head}：檢查過，沒有需要修改的手順。"),
            (a, 0) => format!("{head}：修改了 {a} 個手順。"),
            (a, d) => format!(
                "{head}：修改了 {a} 個手順；另有 {d} 個修改動作上做不到，沿用 {base_name}。"
            ),
        };
        for s in &mut solutions {
            s.warnings.insert(0, note.clone());
            if let Some(n) = undone {
                s.warnings.insert(
                    1,
                    format!("{head}：看完整首後想再改的 {n} 個手順動作上做不到，沒有套用。"),
                );
            }
            s.warnings.extend(solver::partial_warning(&given.skip));
        }
        Ok((solutions, outlook))
    };
    match model.tuning() {
        Some(t) => crate::scoring_v3::with_tuning(t, run),
        None => run(),
    }
}

/// 模型給的手 → 每顆一條限制（有規則的自動分組整組決定）。
fn model_constraints(
    chart: &Chart,
    model: &TemotoModel,
    top: &Solution,
    input: &Features,
    probs: &[[f32; 2]],
) -> Vec<Constraint> {
    let mut constraints = vec![];
    for (i, &ni) in input.order.iter().enumerate() {
        let note = &chart.notes[ni];
        let mut push = |track: bool, p: f32, v3: i8| {
            let h = chosen_hand(p, v3, model.flip_at);
            constraints.push(Constraint {
                note_id: note.id.clone(),
                time: note.time_seconds,
                track,
                hand: h,
                flipped: (h == Hand::R) != (v3 == 1),
                active: true,
            });
        };
        if input.v3_hand[i] >= 0 {
            push(false, probs[i][0], input.v3_hand[i]);
        }
        // WiFi（兩手 2+1）與 V3 中途換手的 Slide 不限制滑行手
        let wifi = note
            .path_id
            .as_deref()
            .and_then(|id| chart.paths.iter().find(|p| p.id == id))
            .is_some_and(|p| p.branches.len() == 2);
        let handover = top
            .assignments
            .iter()
            .filter(|a| a.note_id == note.id && a.part == "slide")
            .count()
            > 1;
        if input.v3_track[i] >= 0 && !wifi && !handover {
            push(true, probs[i][1], input.v3_track[i]);
        }
    }
    if model.grouped() {
        apply_whole_groups(chart, input, probs, &mut constraints);
    }
    constraints
}

/// 每顆都照基座的手。
fn back_to_base(mut constraints: Vec<Constraint>) -> Vec<Constraint> {
    for k in constraints.iter_mut().filter(|k| k.flipped) {
        k.hand = k.hand.other();
        k.flipped = false;
    }
    constraints
}

/// 第二段要換手的步驟（`changes`）改進限制裡，第一段拿掉的也重新加回；沒有限制的
/// （WiFi、中途換手的 Slide）不動。
fn switch_hands(
    chart: &Chart,
    mut constraints: Vec<Constraint>,
    picture: &ShapeInput,
    changes: &[usize],
) -> Vec<Constraint> {
    for step in changes.iter().map(|&i| &picture.steps[i]) {
        let id = &chart.notes[step.note].id;
        let hand = if step.hand > 0 { Hand::L } else { Hand::R };
        if let Some(k) = constraints
            .iter_mut()
            .find(|k| k.track == step.track && &k.note_id == id)
        {
            k.flipped ^= k.hand != hand;
            k.hand = hand;
            k.active = true;
        }
    }
    constraints
}

/// 照限制重新求解的結果，與走得通的那份限制（做不到而拿掉的 `active` 是 false）。
struct Resolved {
    solutions: Vec<Solution>,
    constraints: Vec<Constraint>,
}

/// 基座解這份譜面時的結果，照修正後的手重解時沿用。
struct Given {
    /// 走不下去而略過的音符部分。
    skip: Vec<SkippedPart>,
    /// 放寬接法才走得通的時間範圍（見 solver::HandRules::rescue）。
    rescue: Vec<RescueSpan>,
}

/// 照限制重新求解，走不下去就在卡住的時刻附近拿掉限制再試；都不行回傳 None。
fn resolve(
    retrying: &mut solver::Retrying,
    model: &TemotoModel,
    mut constraints: Vec<Constraint>,
    given: &Given,
) -> Option<Resolved> {
    let mut last_fail: Option<f64> = None;
    let mut strikes = 0;
    let max_relax = if model.uses_base {
        MAX_RELAX
    } else {
        MAX_RELAX_PURE
    };
    for _ in 0..=max_relax {
        let mut rules = build_rules(&constraints);
        rules.skip = given.skip.clone();
        rules.rescue = Some(given.rescue.clone());
        rules.no_gap = true;
        match retrying.solve(&rules) {
            Ok(solutions) => {
                return Some(Resolved {
                    solutions,
                    constraints,
                })
            }
            Err(e) if e.code == "annotation_infeasible" && e.time_seconds.is_some() => {
                let t = e.time_seconds.unwrap();
                strikes = if last_fail.is_some_and(|l| (l - t).abs() < 1e-6) {
                    strikes + 1
                } else {
                    0
                };
                last_fail = Some(t);
                // 第一次只拿掉卡住處前 0.5 秒內的修正；同一處再卡住就擴大範圍、連沿用 V3 的限制也拿掉
                let back = 0.5 * (1 + strikes) as f64;
                let all = strikes > 0;
                let mut removed = 0;
                for k in constraints
                    .iter_mut()
                    .filter(|k| k.active && k.time >= t - back && k.time <= t + 0.05)
                {
                    if all || k.flipped {
                        k.active = false;
                        removed += 1;
                    }
                }
                if removed == 0 && strikes > 3 {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 和 V3 相同時照模型；不同時把握到門檻才改。
    #[test]
    fn corrections_need_enough_confidence() {
        // V3 左手，模型 0.55 偏右：0.5 改，0.6 不改
        assert_eq!(chosen_hand(0.55, 0, 0.5), Hand::R);
        assert_eq!(chosen_hand(0.55, 0, 0.6), Hand::L);
        // 把握 0.7 時兩個門檻都改，左右對稱
        assert_eq!(chosen_hand(0.7, 0, 0.6), Hand::R);
        assert_eq!(chosen_hand(0.3, 1, 0.6), Hand::L);
        assert_eq!(chosen_hand(0.45, 1, 0.6), Hand::R);
        // 和 V3 一致時不看門檻
        assert_eq!(chosen_hand(0.55, 1, 0.9), Hand::R);
        assert_eq!(chosen_hand(0.45, 0, 0.9), Hand::L);
    }

    /// 第二段只換指定的步驟：第一段拿掉的重新加回，其餘照舊；`back_to_base` 每顆都回到基座的手。
    #[test]
    fn second_stage_switches_only_the_asked_steps() {
        let chart = crate::parse_chart("(120){4}1,2,7,8,E", 0.0).unwrap().chart;
        let solution = &solver::solve(&chart, &SolverConfig::v3()).unwrap()[0];
        let order = features(&chart, Some(solution)).order;
        let picture = ShapeInput::new(&chart, solution, &order, &[vec![[0.5; 2]; 4]]);
        let hands: Vec<i8> = picture.steps.iter().map(|s| s.hand).collect();
        assert_eq!(hands, [1, 1, -1, -1]);
        let mut constraints: Vec<Constraint> = picture
            .steps
            .iter()
            .map(|s| Constraint {
                note_id: chart.notes[s.note].id.clone(),
                time: f64::from(s.start),
                track: false,
                hand: if s.hand > 0 { Hand::R } else { Hand::L },
                flipped: false,
                active: true,
            })
            .collect();
        // 第一段想把第二顆改成左手，做不到而拿掉
        constraints[1].hand = Hand::L;
        constraints[1].flipped = true;
        constraints[1].active = false;
        let state = |list: &[Constraint]| -> Vec<(Hand, bool, bool)> {
            list.iter().map(|k| (k.hand, k.flipped, k.active)).collect()
        };
        let base = [Hand::R, Hand::R, Hand::L, Hand::L];
        assert!(back_to_base(constraints.clone())
            .iter()
            .zip(base)
            .all(|(k, hand)| k.hand == hand && !k.flipped));
        let switched = switch_hands(&chart, constraints, &picture, &[1, 2]);
        assert_eq!(
            state(&switched),
            [
                (Hand::R, false, true),
                (Hand::L, true, true),
                (Hand::R, true, true),
                (Hand::L, false, true),
            ]
        );
        // 再換回來就和基座相同，不算修改
        let mut again = picture;
        again.steps[2].hand = 1;
        let back = switch_hands(&chart, switched, &again, &[2]);
        assert_eq!(state(&back)[2], (Hand::L, false, true));
    }

    /// 模型檔標頭可以帶改動門檻（flipAt），沒寫為 0.5。
    #[test]
    fn flip_at_comes_from_header() {
        let bytes: &[u8] = include_bytes!("../models/temoto-1-ruri.temoto");
        assert_eq!(TemotoModel::load(bytes).unwrap().flip_at(), 0.5);
        let len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        let mut header: serde_json::Value = serde_json::from_slice(&bytes[12..12 + len]).unwrap();
        header["flipAt"] = 0.6.into();
        let header = serde_json::to_vec(&header).unwrap();
        let mut edited = bytes[..8].to_vec();
        edited.extend((header.len() as u32).to_le_bytes());
        edited.extend(&header);
        edited.extend(&bytes[12 + len..]);
        assert_eq!(TemotoModel::load(&edited).unwrap().flip_at(), 0.6);
    }

    /// 標頭 `input` 為 "none" 的純模型不看基座的手：基座的手怎麼換，預測都一樣；
    /// 一般模型則會跟著變。
    #[test]
    fn pure_model_ignores_base_hands() {
        let bytes: &[u8] = include_bytes!("../models/temoto-1-ruri.temoto");
        let len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        let mut header: serde_json::Value = serde_json::from_slice(&bytes[12..12 + len]).unwrap();
        header["input"] = "none".into();
        let header = serde_json::to_vec(&header).unwrap();
        let mut edited = bytes[..8].to_vec();
        edited.extend((header.len() as u32).to_le_bytes());
        edited.extend(&header);
        edited.extend(&bytes[12 + len..]);
        let pure = TemotoModel::load(&edited).unwrap();
        let based = TemotoModel::load(bytes).unwrap();
        let chart = crate::parse_chart("(150){8}1,2,3,4,5,6,7,8,E", 0.0)
            .unwrap()
            .chart;
        let mut input = features(&chart, None);
        let (pure_before, based_before) = (pure.predict(&input), based.predict(&input));
        for hand in input.v3_hand.iter_mut() {
            *hand = 1;
        }
        assert_eq!(pure.predict(&input), pure_before);
        assert_ne!(based.predict(&input), based_before);
    }

    /// 整組套用：只在符合規則的打法裡選，而且要比 V3 原本的手更符合模型才改。
    #[test]
    fn whole_group_follows_rule_and_beats_v3() {
        let (r, l) = (true, false);
        // 模型偏向交替（右起），規則允許交替就整組改成右左右
        let alt = [0.8, 0.2, 0.7];
        assert_eq!(group_choice(&alt, &[r, r, r], 1), vec![r, l, r]);
        assert_eq!(group_choice(&alt, &[r, r, r], 2), vec![r, l, r]);
        // 規則只允許同手時不能交替：全右（0.8·0.2·0.7）比全左好，但沒有比 V3 的全右好，照 V3
        assert_eq!(group_choice(&alt, &[r, r, r], 0), vec![r, r, r]);
        // V3 的手比任何打法都符合模型時照 V3（即使 V3 本身不符合規則）
        assert_eq!(group_choice(&alt, &[r, l, r], 0), vec![r, l, r]);
        // 模型偏左：同手規則整組改全左
        assert_eq!(
            group_choice(&[0.1, 0.3, 0.2, 0.4], &[r, l, r, l], 0),
            vec![l; 4]
        );
    }

    /// 打法邊際：固定打法時單顆有 PATTERN_EPS 的機率不同，自由打法用逐顆的機率。
    #[test]
    fn pattern_marginal_mixes_patterns() {
        let eps = PATTERN_EPS;
        assert!((pattern_marginal(&[1.0, 0.0, 0.0, 0.0, 0.0], false, 0.9) - eps).abs() < 1e-6);
        assert!(
            (pattern_marginal(&[0.0, 1.0, 0.0, 0.0, 0.0], true, 0.1) - (1.0 - eps)).abs() < 1e-6
        );
        // 左起交替：偶數顆左、奇數顆右
        assert!((pattern_marginal(&[0.0, 0.0, 1.0, 0.0, 0.0], false, 0.5) - eps).abs() < 1e-6);
        assert!(
            (pattern_marginal(&[0.0, 0.0, 1.0, 0.0, 0.0], true, 0.5) - (1.0 - eps)).abs() < 1e-6
        );
        assert!(
            (pattern_marginal(&[0.0, 0.0, 0.0, 1.0, 0.0], false, 0.5) - (1.0 - eps)).abs() < 1e-6
        );
        assert!((pattern_marginal(&[0.0, 0.0, 0.0, 0.0, 1.0], false, 0.3) - 0.3).abs() < 1e-6);
    }

    /// 分組種類：Touch 優先，其次同鍵、單向逐鍵（含跨 8→1）的階梯、兩顆、其他。
    #[test]
    fn group_types_match_training() {
        let (n, t) = (false, true);
        assert_eq!(group_kind(&[(3, n), (3, n), (3, n)]), 0);
        assert_eq!(group_kind(&[(7, n), (8, n), (1, n)]), 1);
        assert_eq!(group_kind(&[(2, n), (1, n), (8, n)]), 1);
        // 兩顆相鄰不算階梯
        assert_eq!(group_kind(&[(1, n), (2, n)]), 2);
        assert_eq!(group_kind(&[(1, n), (2, n), (4, n)]), 3);
        assert_eq!(group_kind(&[(1, n), (0, t)]), 4);
    }

    fn near(a: f32, b: f64) {
        assert!((a as f64 - b).abs() < 1e-6, "{a} != {b}");
    }

    /// 「手被佔住」（第 2 版特徵，對應 J:\MaiMotionML\hl\occ.py）：長押期間落下的音符記下還沒放開的
    /// 長押（位置、剩餘時間；有基座時記在基座分給的那隻手，另一隻手是 0），長押本身記下期間的音符。
    #[test]
    fn occupied_hands_follow_training() {
        let chart = crate::parse_chart("(120){4}1h[1:1],5,6,E", 0.0)
            .unwrap()
            .chart;
        let input = features(&chart, None);
        let at = |i: usize| &chart.notes[input.order[i]];
        let (hold, tap5, tap6) = (at(0), at(1), at(2));
        assert_eq!(hold.kind, "hold");
        // 長押（0–2 秒）：自己沒有被佔住；期間開始的音符 2 顆
        let r = input.occ[0];
        assert_eq!(r[..4], [0.0; 4]);
        near(r[4], 3f64.ln());
        near(r[5], (tap5.position.x + tap6.position.x) / 2.0);
        // 0.5、1 秒的音符：被 1 個長押佔住，位置是長押的鍵位，還要 1.5、1 秒才放開
        for (i, rest) in [(1, 1.5f64), (2, 1.0)] {
            let r = input.occ[i];
            near(r[0], 2f64.ln());
            near(r[1], hold.position.x);
            near(r[2], hold.position.y);
            near(r[3], (rest * 10.0).ln_1p());
            // 沒有基座：手的欄位都是 0；自己不是長音符
            assert_eq!(r[4..], [0.0; 10]);
        }
        let base = solver::solve(&chart, &SolverConfig::default()).unwrap();
        let top = &base[0];
        let input = features(&chart, Some(top));
        let right = top
            .assignments
            .iter()
            .find(|a| a.note_id == hold.id && a.part == "contact")
            .unwrap()
            .hand
            == Hand::R;
        let (on, off) = if right {
            (OCC_R, OCC_L)
        } else {
            (OCC_L, OCC_R)
        };
        for (i, tap) in [(1, tap5), (2, tap6)] {
            let r = input.occ[i];
            assert_eq!(r[on[0]], 1.0);
            near(r[on[1]], hold.position.x);
            near(r[on[2]], hold.position.y);
            let d = (hold.position.x - tap.position.x).hypot(hold.position.y - tap.position.y);
            near(r[on[3]], d);
            for c in off {
                assert_eq!(r[c], 0.0);
            }
        }
    }

    /// Slide 從開始滑才佔住手（拍星星到開始滑之間手是空的）；滑行中的位置依進度取軌跡上的點。
    #[test]
    fn slide_occupies_hand_only_while_moving() {
        // 120 BPM：星星 0 秒、0.5 秒開始滑、1 秒滑完；3 在 0.25 秒、7 在 0.875 秒
        let chart = crate::parse_chart("(120){16}1-5[4:1],,3,,,,,7,E", 0.0)
            .unwrap()
            .chart;
        let input = features(&chart, None);
        let slide = &chart.notes[input.order[0]];
        assert_eq!(slide.kind, "slide");
        assert_eq!(input.occ[1], [0.0; OCC_COLS]);
        let r = input.occ[2];
        near(r[0], 2f64.ln());
        near(r[3], 1.25f64.ln_1p());
        // 滑了 3/4：取軌跡上 round(0.75 × (點數 − 1)) 那一點（直線只有起點、終點兩點 → 終點），
        // 不是星星的位置
        let end = chart.paths[0].samples.last().unwrap();
        near(r[1], end.x);
        near(r[2], end.y);
        assert!((end.x - slide.position.x).abs() > 0.5);
        // 滑行期間（0.5–1 秒）開始的音符只有 7
        let seven = &chart.notes[input.order[2]];
        near(input.occ[0][4], 2f64.ln());
        near(input.occ[0][5], seven.position.x);
    }

    /// 「兩手現在在哪裡」（第 3 版特徵，對應 J:\MaiMotionML\hl\handpos.py）：照基座的手走，
    /// 記下這一步離兩手多遠、同一個鍵上一次是誰、星星頭和滑行是不是同一隻手、是不是一筆畫。
    #[test]
    fn hand_positions_follow_training() {
        // 120 BPM 八分：1、8、1、(1,8 同時)，各隔 0.25 秒
        let chart = crate::parse_chart("(120){8}1,8,1,1/8,E", 0.0)
            .unwrap()
            .chart;
        let mut order: Vec<usize> = (0..chart.notes.len()).collect();
        order.sort_by(|&a, &b| {
            let (na, nb) = (&chart.notes[a], &chart.notes[b]);
            na.time_seconds
                .partial_cmp(&nb.time_seconds)
                .unwrap()
                .then(na.position.x.partial_cmp(&nb.position.x).unwrap())
        });
        let notes: Vec<&Note> = order.iter().map(|&i| &chart.notes[i]).collect();
        // 排序後：1、8、1、8（x 較小）、1
        assert_eq!(
            notes.iter().map(|n| n.button).collect::<Vec<_>>(),
            [1, 8, 1, 8, 1]
        );
        let d = (notes[0].position.x - notes[1].position.x)
            .hypot(notes[0].position.y - notes[1].position.y);
        // 基座：右、左、左（同一個鍵換了手）、最後同時兩顆左右顛倒（8 右、1 左）
        let rows = handpos_rows(&notes, &[1, 0, 0, 1, 0], &[-1; 5]);
        // 第一顆：兩手都還沒用過
        assert_eq!(rows[0][0], 1.0);
        assert_eq!(rows[0][1..5], [0.0; 4]);
        assert_eq!(rows[0][5..7], [2.0, 2.0]);
        assert_eq!(rows[0][7], 1.0);
        // 第二顆（8，左手）：左手還沒有位置；右手 0.25 秒前用過；8 在左邊
        assert_eq!(rows[1][4], 0.0);
        near(rows[1][6], 0.25);
        assert_eq!(rows[1][7], 1.0);
        // 第三顆（1，基座給左手）：左手在 8、右手就在 1 上 → 基座選了遠的手；同一個鍵上一次是另一隻手
        near(rows[2][1], d);
        near(rows[2][2], 0.0);
        near(rows[2][3], d);
        assert_eq!(rows[2][4], 1.0);
        assert_eq!(rows[2][7], -1.0);
        assert_eq!(rows[2][8], -1.0);
        near(rows[2][9], 0.5);
        // 同時兩顆：8 給右手、1 給左手 → 左右顛倒；這時兩手都停在 1，怎麼分移動距離都一樣
        for i in [3, 4] {
            near(rows[i][10], 0.0);
            assert_eq!(rows[i][11], -1.0);
        }
        // 第三顆改給右手：同時兩顆之前右手在 1、左手在 8，顛倒著分兩手都要換位置，對調就都不用動
        let swapped = handpos_rows(&notes, &[1, 0, 1, 1, 0], &[-1; 5]);
        assert_eq!(swapped[2][8], 1.0);
        for i in [3, 4] {
            near(swapped[i][10], 2.0 * d);
            assert_eq!(swapped[i][11], -1.0);
        }
        // 沒有滑行
        assert!(rows.iter().all(|r| r[12..] == [0.0; 5]));

        // 兩條接在一起的 Slide：1-5 滑完接 5-1。基座：第一條頭和滑行都右手，第二條頭左手、滑行右手
        let chart = crate::parse_chart("(120){4}1-5[4:1],,5-1[4:1],,E", 0.0)
            .unwrap()
            .chart;
        let notes: Vec<&Note> = chart.notes.iter().collect();
        assert!(notes.len() == 2 && notes[0].time_seconds < notes[1].time_seconds);
        let rows = handpos_rows(&notes, &[1, 0], &[1, 1]);
        assert_eq!(rows[0][12..14], [1.0, 1.0]);
        assert_eq!(rows[0][16], 0.0);
        // 第二條：頭左手、滑行右手 → 不同手；右手上一個動作正好滑到這個起點 → 一筆畫
        assert_eq!(rows[1][13], -1.0);
        assert_eq!(rows[1][16], 1.0);
    }

    /// 第 2 版模型檔：輸入多 `OCC_COLS` 維、第 3 版多 `HANDPOS_COLS` 維；第 1 版照舊，第 4 版以後拒絕。
    #[test]
    fn feature_version_sets_inputs() {
        let bytes: &[u8] = include_bytes!("../models/temoto-1-ruri.temoto");
        let len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        let header: serde_json::Value = serde_json::from_slice(&bytes[12..12 + len]).unwrap();
        let with_version = |v: u64| {
            let mut h = header.clone();
            h["featureVersion"] = v.into();
            let h = serde_json::to_vec(&h).unwrap();
            let mut edited = bytes[..8].to_vec();
            edited.extend((h.len() as u32).to_le_bytes());
            edited.extend(&h);
            edited.extend(&bytes[12 + len..]);
            TemotoModel::load(&edited)
        };
        assert!(with_version(1).is_ok());
        // ruri 的權重是第 1 版的維度，標成第 2 版就對不上
        let err = with_version(2).err().unwrap();
        assert!(err.contains("維"), "{err}");
        let err = with_version(3).err().unwrap();
        assert!(err.contains("維"), "{err}");
        assert!(with_version(4).is_err());
    }
}
