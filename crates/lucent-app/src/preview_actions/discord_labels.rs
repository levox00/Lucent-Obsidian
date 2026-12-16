//! Discord UI Automation exposes localized accessible names, with no stable AutomationId.
//! Use the call status and exact personal button names, independently of Lucent's locale.
//! Rows follow Discord's public client labels (2026-12). Indonesian uses the English call fallback.
//! Columns are voice, video, mute, unmute, deafen, undeafen, disconnect.
use super::Action;

const CALLS: &[[&str; 7]] = &[
    ["свързано гласово устройство", "свързано видео устройство", "изкл. на звука", "вкл. на звука", "заглушаване", "премахване на заглушаване", "прекъсни връзката"], // bg
    ["hlas připojen", "video připojeno", "ztlumit", "zrušit ztlumení", "ztlumit zvuk", "zrušit ztlumení zvuk", "odpojit"], // cs
    ["stemmetilsluttet", "videotilsluttet", "gør stum", "ophæv stumhed", "gør døv", "ophæv døvhed", "frakobl"], // da
    ["sprachchat verbunden", "video verbunden", "stummschalten", "stummschaltung aufheben", "ein- und ausgabe deaktivieren", "ein- und ausgabe aktivieren", "verbindung trennen"], // de
    ["η φωνή συνδέθηκε", "η βιντεοκλήση συνδέθηκε", "σίγαση", "κατάργηση σίγασης", "κώφωση", "κατάργηση κώφωσης", "αποσύνδεση"], // el
    ["voice connected", "video connected", "mute", "unmute", "deafen", "undeafen", "disconnect"], // en-GB, en-US, id
    ["voz conectada", "video conectado", "silenciar", "desactivar silencio", "ensordecer", "desactivar ensordecimiento", "desconectar"], // es-419
    ["voz conectada", "vídeo conectado", "silenciar", "desactivar silencio", "ensordecer", "desactivar ensordecimiento", "desconectar"], // es-ES
    ["äänet yhdistetty", "videokuva yhdistetty", "mykistä", "poista mykistys", "hiljennä", "poista hiljennys", "katkaise yhteys"], // fi
    ["voix connectée", "vidéo connectée", "rendre muet", "ne plus rendre muet", "mettre en sourdine", "rétablir le son", "déconnecter"], // fr
    ["वॉयस कनेक्ट हो गई है", "वीडियो कनेक्ट हो गई है", "म्यूट करें", "अनम्यूट करें", "आवाज़ बंद करना", "आवाज़ ऑन करना", "डिस्कनेक्ट करें"], // hi
    ["glas povezan", "video povezan", "isključi mikrofon", "ukini utišavanje", "isključi zvuk", "uključi zvuk", "prekini vezu"], // hr
    ["hang csatlakoztatva", "videó csatlakoztatva", "némítás", "némítás visszavonása", "süketítés", "süketítés ki", "szétkapcsolás"], // hu
    ["connesso al canale vocale", "connesso alla videochiamata", "silenzia", "togli il silenziamento al microfono", "silenzia l'audio", "riattiva audio", "disconnetti"], // it
    ["通話中", "ビデオ接続完了", "ミュート", "ミュート解除", "スピーカーミュート", "スピーカーミュート解除", "切断"], // ja
    ["음성 연결됨", "영상 연결됨", "음소거", "음소거 해제", "헤드셋 음소거", "헤드셋 음소거 해제하기", "연결 끊기"], // ko
    ["prisijungta prie pokalbio", "vaizdas prijungtas", "nutildyti", "atšaukti nutildymą", "išjungti garsą", "įjungti garsą", "atsijungti"], // lt
    ["spraak gekoppeld", "videogekoppeld", "dempen", "dempen opheffen", "onhoorbaar maken", "hoorbaar maken", "verbinding verbreken"], // nl
    ["tale er tilkoblet", "video er tilkoblet", "demp", "opphev demping", "slå av lyd", "slå på lyd", "koble fra"], // no
    ["nawiązano połączenie", "połączono z czatem wideo", "wycisz", "wyłącz wyciszenie", "wyłącz dźwięk", "włącz dźwięk", "rozłącz"], // pl
    ["voz conectada", "vídeo conectado", "silenciar", "dessilenciar", "desativar áudio", "reativar áudio", "desconectar"], // pt-BR
    ["voce conectată", "video conectat", "oprește sunetul", "pornește sunetul", "dezactivează sunetul", "reactivează sunetul", "deconectează-te"], // ro
    ["голосовая связь подключена", "видео подключено", "заглушить", "вкл. микрофон", "откл. звук", "вкл. звук", "отключиться"], // ru
    ["röst ansluten", "video ansluten", "tysta", "sluta tysta", "ljud av", "ljud på", "koppla från"], // sv-SE
    ["เชื่อมต่อเสียงแล้ว", "เชื่อมต่อวิดีโอแล้ว", "ปิดเสียง", "เปิดเสียง", "ปิดการได้ยิน", "เปิดการได้ยิน", "ตัดการเชื่อมต่อ"], // th
    ["ses bağlantısı kuruldu", "görüntülü bağlantı kuruldu", "sustur", "susturmayı kaldır", "sağırlaştır", "sağırlığı kaldır", "bağlantıyı kes"], // tr
    ["голосовий зв'язок підключено", "відео підключено", "заглушити", "увімкнути мікрофон", "вимкнути звук", "увімкнути звук", "відключитися"], // uk
    ["đã kết nối giọng nói", "đã kết nối video", "tắt âm", "bỏ tắt âm", "tắt tiếng", "bỏ tắt tiếng", "ngắt kết nối"], // vi
    ["语音已连接", "视频已连接", "静音", "取消静音", "耳机静音", "取消耳机静音", "断开连接"], // zh-CN
    ["語音已連線", "視訊已連線", "靜音", "解除靜音", "拒聽", "解除拒聽", "中斷連接"], // zh-TW
];

pub(super) fn normalize(label: &str) -> String {
    label.trim_matches(|c: char| c.is_whitespace() || matches!(c, '\u{200e}' | '\u{200f}' | '\u{2066}'..='\u{2069}')).to_lowercase()
}

pub(super) fn connected(name: &str) -> bool {
    // The latency can precede the connection text.
    let ends = |status: &str| name.strip_suffix(status).is_some_and(|p| p.is_empty() || p.ends_with(char::is_whitespace));
    CALLS.iter().any(|row| ends(row[0]) || ends(row[1])) || ends("sprachverbindung hergestellt")
}

pub(super) fn action(name: &str) -> Option<Action> {
    use Action::*;
    // Older German clients.
    match name {
        "taubschalten" => return Some(Deafen),
        "taubschaltung aufheben" => return Some(Undeafen),
        "anruf beenden" => return Some(Disconnect),
        _ => {}
    }
    const ACTIONS: [Action; 5] = [Mute, Unmute, Deafen, Undeafen, Disconnect];
    CALLS.iter().find_map(|row| row[2..].iter().position(|&s| s == name).map(|i| ACTIONS[i]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_call_labels_resolve_without_cross_language_collisions() {
        for row in CALLS {
            assert!(connected(&format!("25 ms {}", row[0])));
            assert!(connected(row[1]));
            for (s, a) in row[2..].iter().zip([Action::Mute, Action::Unmute, Action::Deafen, Action::Undeafen, Action::Disconnect]) {
                assert!(!s.is_empty());
                assert_eq!(action(&normalize(s)), Some(a), "{s}");
            }
        }
    }

    #[test]
    fn exact_names_only_and_legacy_german_remains_supported() {
        assert_eq!(action(&normalize(" Ein- und Ausgabe deaktivieren ")), Some(Action::Deafen));
        assert_eq!(action(&normalize("Taubschaltung aufheben")), Some(Action::Undeafen));
        assert_eq!(action(&normalize("\u{200e}断开连接")), Some(Action::Disconnect));
        assert_eq!(action(&normalize("Mute notification sounds")), None);
        assert_eq!(action("disconnect user"), None);
        assert!(!connected("voice disconnected"));
        assert!(!connected("reconnecting"));
    }
}
