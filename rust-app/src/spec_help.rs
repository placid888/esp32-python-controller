//! 給新手看的專精說明：40 個專精各是什麼角色、好不好上手、打起來是什麼感覺。
//!
//! 文字是自己寫的，代號和 `python/data/*_talents.json` 一樣。

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ease {
    Easy,
    Middle,
    Hard,
}

impl Ease {
    pub fn word(self) -> &'static str {
        match self {
            Self::Easy => "好上手",
            Self::Middle => "要練一下",
            Self::Hard => "比較難",
        }
    }
}

pub struct Help {
    class: &'static str,
    spec: &'static str,
    /// 近戰輸出、坦克…
    pub role: &'static str,
    pub ease: Ease,
    /// 名單上的一句
    pub tag: &'static str,
    /// 說明頁的一段
    pub text: &'static str,
}

const fn h(class: &'static str, spec: &'static str, role: &'static str, ease: Ease, tag: &'static str, text: &'static str) -> Help {
    Help { class, spec, role, ease, tag, text }
}

const MELEE: &str = "近戰輸出";
const RANGED: &str = "遠程輸出";
const TANK: &str = "坦克";
const HEAL: &str = "補師";
use Ease::{Easy, Hard, Middle};

const ALL: [Help; 40] = [
    h("warrior", "arms", MELEE, Easy, "一把大武器，一下很痛", "拿一把雙手大武器，出手慢但每一下都很重。技能不多，看到亮了就按，很適合第一次玩。"),
    h("warrior", "fury", MELEE, Easy, "兩把大武器，一直砍", "左右手各拿一把大武器，出手很快，停不下來。打到怪會回血，一個人練等很穩。"),
    h("warrior", "protection", TANK, Middle, "拿盾牌擋在最前面", "拿盾牌站在最前面讓怪打。很難死，可以一次拉好幾隻，但單打一隻比較慢；進副本要帶路，壓力比較大。"),
    h("paladin", "retribution", MELEE, Easy, "雙手武器，會補自己", "攢聖能，滿了就用大招打出去。穿重甲、會補血、還有無敵，犯錯也不容易死，非常適合新手。"),
    h("paladin", "protection", TANK, Middle, "拿盾牌，一次打一群", "拿盾牌站在最前面，丟出去的盾會彈好幾隻。一個人打一群怪很安全；進副本要負責把怪引在自己身上。"),
    h("paladin", "holy", HEAL, Middle, "站在前面補別人", "負責幫隊友補血，可以站在近戰的位置邊打邊補。一個人練等傷害比較低，適合喜歡幫人的玩家。"),
    h("hunter", "beast_mastery", RANGED, Easy, "寵物幫你擋怪", "寵物衝上去打，你在遠處一邊跑一邊射，不用站著不動。全遊戲最好上手的專精之一。"),
    h("hunter", "marksmanship", RANGED, Middle, "站遠遠的，一箭很痛", "站定瞄準，一箭傷害很高。有些招要站著不動才能放，怪靠近時要會拉開距離。"),
    h("hunter", "survival", MELEE, Middle, "拿武器和寵物一起上", "獵人裡唯一站在怪旁邊打的，丟炸彈、和寵物一起衝。按鍵比較多，節奏快。"),
    h("rogue", "outlaw", MELEE, Easy, "雙刀快打，能打一群", "正面快打，出手很快，能同時打好幾隻。有打斷和暈怪，不用一直繞到怪背後，練等最省事。"),
    h("rogue", "assassination", MELEE, Middle, "上毒和流血，慢慢放倒", "拿兩把匕首，先讓怪流血、中毒，再補重的。傷害要一點時間才出來，要記得流血快沒了就補上。"),
    h("rogue", "subtlety", MELEE, Hard, "躲在暗處，瞬間爆發", "拿匕首，靠潛行和短時間的大爆發。要算好時機一口氣放完，按錯差很多，建議玩熟了再試。"),
    h("priest", "holy", HEAL, Easy, "最直覺的補師", "誰缺血就補誰，單人、多人的補血招都有。一個人練等比較慢，但不容易死。"),
    h("priest", "discipline", HEAL, Hard, "靠打怪來補隊友", "先幫隊友上盾，再打怪，傷害會變成補血。要先猜到誰會受傷，新手比較難抓。"),
    h("priest", "shadow", RANGED, Middle, "讓怪身上一直扣血", "用暗影魔法讓怪持續扣血，再接大招。怪多時很強；要記得效果快沒了就補上。"),
    h("death_knight", "frost", MELEE, Easy, "冰霜重擊，一下很痛", "拿一把大武器或兩把單手武器，攢資源後打出很重的冰霜傷害。穿重甲，節奏好懂。"),
    h("death_knight", "unholy", MELEE, Middle, "帶殭屍一起打", "讓怪生病，再叫出殭屍大軍一起打。傷害要先鋪好才會高，要記的東西多一點。"),
    h("death_knight", "blood", TANK, Middle, "打怪會大量回血", "站在最前面，靠打怪把血吸回來。一個人能打很硬的怪；血會大起大落，要看準時機回血。"),
    h("shaman", "enhancement", MELEE, Middle, "雙武器加閃電火焰", "拿兩把武器近身打，常常會跳出可以馬上放的閃電。很熱鬧，亮的技能多，要看哪個先按。"),
    h("shaman", "elemental", RANGED, Easy, "遠遠的丟閃電熔岩", "在遠處丟閃電和熔岩，攢滿了放大招，一次能打一群。不少招要站著唸。"),
    h("shaman", "restoration", HEAL, Middle, "一次補好幾個人", "補血會在隊友之間彈，大家站在一起時特別強。還有圖騰可以幫忙，按鍵比較多。"),
    h("mage", "frost", RANGED, Easy, "把怪凍住慢慢打", "會讓怪變慢、凍住，怪很難走到你面前。亮了就按，節奏清楚，法師裡最適合新手。"),
    h("mage", "fire", RANGED, Middle, "靠暴擊連丟大火球", "一直暴擊，再接馬上能放的大火球，打起來很爽快。要會抓連續暴擊的時機。"),
    h("mage", "arcane", RANGED, Middle, "管好法力，一口氣爆發", "越打越痛，但也越耗法力，要算好什麼時候全力打、什麼時候省。招不多，但要會管法力。"),
    h("warlock", "affliction", RANGED, Middle, "上詛咒，讓怪自己倒", "給怪上好幾個持續扣血的效果，邊走邊等牠倒。有惡魔幫你擋，練等很安全；要記得補效果。"),
    h("warlock", "demonology", RANGED, Middle, "叫一群惡魔幫你打", "一直叫小惡魔出來圍毆，惡魔越多越痛。有惡魔擋怪很安全；不少招要站著唸。"),
    h("warlock", "destruction", RANGED, Easy, "站著丟很痛的火", "唸出又慢又重的火焰魔法，一下一大塊血。技能少、好懂，只是要站著唸。"),
    h("monk", "windwalker", MELEE, Middle, "拳腳連打，動作很快", "用拳腳連續出招，不要連按同一招傷害才高。移動很靈活，打起來很帥，要記得換著按。"),
    h("monk", "brewmaster", TANK, Hard, "把受的傷害拖到後面", "站在最前面，把受到的傷害慢慢分掉，再喝酒清掉。很有特色，但新手不容易看懂自己危不危險。"),
    h("monk", "mistweaver", HEAL, Middle, "邊打邊補都可以", "用迷霧幫隊友補血，也可以上前揮拳，一邊打一邊補。很靈活，要自己判斷什麼時候打、什麼時候補。"),
    h("druid", "feral", MELEE, Hard, "變成豹，抓到流血", "變成豹，用流血慢慢耗死怪，還能潛行。要一直記著流血剩多久、能量夠不夠，按鍵比較緊。"),
    h("druid", "balance", RANGED, Easy, "遠遠的丟日火月火", "變成梟獸，在遠處輪流用太陽和月亮的魔法，攢滿放大招。打一群很強，節奏不快。"),
    h("druid", "guardian", TANK, Easy, "變成熊，血很厚", "變成大熊站在最前面，血多、技能少。坦克裡很好上手，一個人拉一群怪也很穩。"),
    h("druid", "restoration", HEAL, Middle, "先放好，讓血慢慢回", "先幫隊友放上持續回血的效果，可以邊跑邊補。要提早放，等血掉了才補會來不及。"),
    h("demon_hunter", "havoc", MELEE, Easy, "衝來衝去，技能很少", "跑得很快，衝刺、滑翔、雙刀連砍。按鍵很少又會回血，非常適合新手。"),
    h("demon_hunter", "vengeance", TANK, Easy, "會跳的坦克，會回血", "跳進怪群裡放火，邊打邊吸血。技能少、移動快，一個人打一群很輕鬆。"),
    h("demon_hunter", "devourer", RANGED, Middle, "虛無魔法，不用貼身", "較新的專精，在中距離用虛無魔法打，攢夠了變身爆發。比災虐多一點要注意的事。"),
    h("evoker", "devastation", RANGED, Middle, "噴火的龍，中距離打", "龍族專用，按住噴火、按越久越強。射程比其他遠程短，不能站太遠；放招時很華麗。"),
    h("evoker", "augmentation", "輔助輸出", Hard, "讓隊友變強", "自己打得不多，主要是讓隊友變痛。一個人玩看不出效果，要有固定隊友才好玩，不建議新手先選。"),
    h("evoker", "preservation", HEAL, Middle, "用龍息補一排隊友", "往前噴一口氣就能補一排人，還能把隊友的血倒回去。射程短，要站在隊友附近。"),
];

pub fn of(class: &str, spec: &str) -> Option<&'static Help> {
    ALL.iter().find(|h| h.class == class && h.spec == spec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn every_spec_in_the_data_has_words() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../python");
        let mut n = 0;
        for class in ["warrior", "paladin", "hunter", "rogue", "priest", "death_knight", "shaman", "mage", "warlock", "monk", "druid", "demon_hunter", "evoker"] {
            let (cid, data) = crate::talent_guide::load_class_data(&dir, class).unwrap();
            assert_eq!(cid, class);
            for (spec, _) in crate::talent_guide::specs(&data) {
                let h = of(class, &spec).unwrap_or_else(|| panic!("{class} {spec}"));
                assert!(h.tag.chars().count() <= 11 && h.text.chars().count() <= 60, "{class} {spec} 太長");
                n += 1;
            }
        }
        assert_eq!(n, ALL.len());
    }
}
