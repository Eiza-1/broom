//! Puts requests in other languages into the English words Broom's rules know. Works offline from a word list.
use std::collections::HashMap;
use std::sync::OnceLock;

/// "english: words that mean it". Phrases are fine. Words that also mean something else in English are left out.
const WORDS: [&str; 18] = [
    // Spanish
    "clean: limpia, limpiar, limpie, limpieza, vacia, vaciar; uninstall: desinstala, desinstalar, desinstale; delete: borra, borrar, borre, elimina, eliminar, elimine, quita, quitar, quítame; \
     everything: todo, todos, todas; except: excepto, salvo, menos; unwanted: ya no quiero, ya no necesito, ya no uso, no quiero, no necesito; and: y; apps: aplicaciones, programas; find: busca, buscar, encuentra, encontrar; \
     duplicates: duplicados, duplicadas, repetidos; photos: fotos, imágenes; old: viejas, viejos, antiguas, antiguos; blurry: borrosas, borrosos; temp: temporales; cache: caché; space: espacio; browsers: navegadores; \
     recycle bin: papelera, papelera de reciclaje; files: archivos, ficheros; named: llamado, llamados, llamada; unused: sin usar; hidden: ocultos, oculto; slow: lento, lenta; help: ayuda; update: actualiza, actualizar; games: juegos; from: de, del",
    // French
    "clean: nettoie, nettoyer, nettoyez, vider, vide; uninstall: désinstalle, désinstaller, désinstallez; delete: supprime, supprimer, supprimez, efface, effacer, enlève, enlever; everything: tout, tous, toutes; \
     except: sauf, excepté; not: ne; unwanted: je ne veux plus, je n'ai plus besoin, je n'utilise plus, je ne veux pas; and: et; apps: applications, logiciels, programmes; find: cherche, chercher, trouve, trouver; duplicates: doublons; \
     old: vieilles, vieux, anciennes, anciens; blurry: floues, flous; temp: temporaires; space: espace; browsers: navigateurs; recycle bin: corbeille; files: fichiers; named: nommé, nommés, appelé; unused: inutilisées, inutilisés; \
     hidden: cachés, caché; slow: lent, lente; help: aide; update: mettre à jour, mets à jour; games: jeux; from: du",
    // Portuguese
    "clean: limpa, limpar, limpe, esvaziar; uninstall: desinstala, desinstalar, desinstale; delete: apaga, apagar, apague, exclui, excluir, exclua, remova, remover, tira; everything: tudo; except: exceto; not: não; \
     unwanted: não quero mais, não preciso mais, não uso mais, não quero, não preciso; and: e; apps: aplicativos, aplicações; find: procura, procurar, encontre, encontrar, achar; duplicates: duplicados, duplicadas; old: velhas, velhos, antigas, antigos; \
     blurry: desfocadas, borradas; temp: temporários; space: espaço; recycle bin: lixeira, reciclagem; files: arquivos, ficheiros; named: chamado, chamados; unused: não usados; hidden: ocultos, escondidos; slow: lento; help: ajuda; update: atualizar, atualiza; games: jogos; from: do, da",
    // German
    "clean: reinige, reinigen, säubere, säubern, bereinige, bereinigen, putze, leere, leeren; uninstall: deinstalliere, deinstallieren, deinstallier; delete: lösche, löschen, lösch, entferne, entfernen; everything: alles, alle; except: außer, ausser; \
     notclause: nicht; unwanted: nicht mehr, brauche ich nicht, will ich nicht; and: und; apps: programme, anwendungen; find: finde, finden, suche, suchen; duplicates: duplikate, doppelte; old: alte, alten; blurry: unscharfe, verschwommene; \
     photos: bilder; temp: temporäre, temporären; space: speicher, speicherplatz; recycle bin: papierkorb; files: dateien, datei; named: namens, genannt; unused: unbenutzte, ungenutzte; hidden: versteckte, versteckten; slow: langsam; help: hilfe; update: aktualisiere, aktualisieren; games: spiele; from: von",
    // Italian
    "clean: pulisci, pulire, svuota, svuotare; uninstall: disinstalla, disinstallare; delete: cancella, cancellare, rimuovi, rimuovere, togli, togliere; everything: tutto, tutti, tutte; except: tranne, eccetto; not: non; \
     unwanted: non voglio più, non mi serve più, non uso più, non voglio; apps: applicazioni, programmi; find: trova, trovare, cerca, cercare; duplicates: duplicati, doppioni; photos: foto, immagini; old: vecchie, vecchi; blurry: sfocate, mosse; temp: temporanei; \
     space: spazio; recycle bin: cestino; named: chiamato, chiamati; unused: inutilizzate, inutilizzati; hidden: nascosti; slow: lento; help: aiuto; update: aggiorna, aggiornare; games: giochi",
    // Dutch
    "clean: opschonen, schoonmaken, maak schoon, leeg; uninstall: deïnstalleer, deïnstalleren, de-installeer; delete: verwijder, verwijderen, wis, wissen; except: behalve; notclause: niet; unwanted: niet meer, wil ik niet, heb ik niet nodig; and: en; \
     find: zoek, zoeken, vind; duplicates: duplicaten, dubbele; old: oude; blurry: wazige; temp: tijdelijke; space: ruimte; recycle bin: prullenbak; files: bestanden, bestand; named: genaamd; unused: ongebruikte; hidden: verborgen; slow: traag, langzaam; update: bijwerken; games: spellen",
    // Turkish
    "clean: temizle, temizler misin, boşalt; uninstall: kaldır, kaldırır mısın; delete: sil, siler misin; not delete: silme, kaldırma; everything: hepsini, her şeyi, tümünü; except: hariç, dışında; unwanted: artık istemiyorum, istemiyorum, kullanmıyorum; and: ve; \
     apps: uygulamalar, uygulamaları, programları; find: bul, ara; duplicates: yinelenen, kopyaları; photos: fotoğraflar, fotoğrafları; old: eski; blurry: bulanık; temp: geçici; cache: önbellek, önbelleği; space: alan; recycle bin: geri dönüşüm kutusu, geri dönüşüm kutusunu; \
     files: dosyalar, dosyaları, dosya; named: adlı, isimli; unused: kullanılmayan; hidden: gizli; slow: yavaş; help: yardım; update: güncelle; games: oyunlar, oyunları",
    // Polish
    "clean: wyczyść, wyczyścić, posprzątaj, opróżnij; uninstall: odinstaluj, odinstalować; delete: usuń, usunąć, skasuj; everything: wszystko, wszystkie; except: oprócz, poza; not: nie; unwanted: nie chcę już, już nie chcę, nie potrzebuję, nie używam; and: i; \
     apps: aplikacje, programy; find: znajdź, szukaj; duplicates: duplikaty; photos: zdjęcia; old: stare; blurry: rozmazane; temp: tymczasowe; space: miejsce, miejsca; recycle bin: kosz; files: pliki, plik; named: o nazwie; unused: nieużywane; hidden: ukryte; slow: wolny; help: pomoc; update: zaktualizuj; games: gry",
    // Indonesian and Malay
    "clean: bersihkan, membersihkan, kosongkan; uninstall: copot, copot pemasangan, nyahpasang; delete: hapus, menghapus, hapuskan, buang, padam, padamkan; everything: semua, semuanya; except: kecuali; not: jangan; unwanted: tidak mau lagi, tidak butuh, tidak perlu, gak butuh, tak nak; \
     and: dan; apps: aplikasi; find: cari, temukan; duplicates: duplikat, ganda; old: lama; blurry: buram, kabur; temp: sementara; space: ruang; recycle bin: tempat sampah; files: berkas; named: bernama; unused: tidak terpakai; hidden: tersembunyi; slow: lambat, lemot; help: bantuan; update: perbarui; games: permainan",
    // Vietnamese
    "clean: dọn dẹp, dọn, làm sạch; uninstall: gỡ cài đặt, gỡ bỏ; delete: xóa, xoá; everything: tất cả, mọi thứ; except: ngoại trừ, trừ; not: đừng, không; unwanted: không muốn, không cần, không dùng; and: và; apps: ứng dụng, phần mềm; find: tìm; duplicates: trùng lặp; \
     photos: ảnh, hình ảnh; old: cũ; blurry: mờ; temp: tạm thời; cache: bộ nhớ đệm; space: dung lượng; recycle bin: thùng rác; files: tệp, tập tin; named: tên là; unused: không sử dụng; hidden: ẩn; slow: chậm; help: trợ giúp; update: cập nhật; games: trò chơi",
    // Nigerian Pidgin, plus Yoruba, Hausa and Igbo
    "uninstall: comot, commot, komot; unwanted: no want, no dey use, no need; everything: everytin, evritin, gbogbo, komai, ihe niile; delete: pa rẹ́, goge, share, hichapụ; clean: tsaftace, hichaa, nu; find: find am, nemo, chọta; and: kuma, àti",
    // Russian and Ukrainian
    "clean: очисти, очистить, почисти, почистить, очистити; uninstall: деинсталлируй, деинсталлировать, видали програму, удали программу; delete: удали, удалить, удалите, убери, убрать, сотри, видали, видалити; everything: всё, все, усе, все что связано; except: кроме, крім; not: не; \
     unwanted: больше не нужен, больше не нужна, не нужен, не нужна, не хочу, більше не потрібен; and: и, та; apps: приложения, программы, програми; find: найди, найти, знайди; duplicates: дубликаты, дублікати; photos: фото, фотографии; old: старые, старі; blurry: размытые; temp: временные, тимчасові; cache: кэш, кеш; \
     space: место, місце; browsers: браузеры; recycle bin: корзину, корзина, кошик; files: файлы, файл, файли; named: с именем, под названием; unused: неиспользуемые; hidden: скрытые, приховані; slow: тормозит, медленно; help: помощь, допомога; update: обнови, обновить, онови; games: игры, ігри; chrome: хром; google: гугл; steam: стим; discord: дискорд; valorant: валорант; telegram: телеграм",
    // Arabic
    "clean: نظف, تنظيف, نظّف, افرغ, أفرغ; uninstall: الغ تثبيت, إلغاء تثبيت, ألغ تثبيت, الغاء تثبيت; delete: احذف, حذف, امسح, مسح, أزل, ازل; everything: كل شيء, كل شئ, الكل, جميع, كل; except: ما عدا, باستثناء, إلا; not: لا; unwanted: لا أريد, لا اريد, لم أعد أحتاج, لا أحتاج; \
     apps: التطبيقات, البرامج, تطبيقات, برامج; find: ابحث عن, ابحث, اعثر على; duplicates: المكررة, مكررة; photos: الصور, صور; old: القديمة, قديمة; blurry: الضبابية; temp: المؤقتة, مؤقتة; cache: الكاش; space: مساحة; recycle bin: سلة المحذوفات, سلة المهملات; files: الملفات, ملفات, ملف; \
     named: باسم, اسمه; unused: غير المستخدمة; hidden: المخفية, مخفية; slow: بطيء; help: مساعدة; update: تحديث, حدث; games: الألعاب; chrome: كروم; google: جوجل, غوغل; steam: ستيم; discord: ديسكورد; valorant: فالورانت; netflix: نتفلكس, نتفليكس",
    // Hindi
    "clean: साफ करो, साफ़ करो, साफ करें, साफ़ करें, साफ, साफ़; uninstall: अनइंस्टॉल, अनइंस्टॉल करो; delete: हटाओ, हटाएं, हटा दो, हटा, मिटाओ, मिटा दो, डिलीट; everything: सब कुछ, सब, सभी; except: छोड़कर, सिवाय, के अलावा; not: मत; unwanted: नहीं चाहिए, ज़रूरत नहीं; and: और; \
     apps: ऐप्स, ऐप, एप्स; find: ढूंढो, खोजो, ढूँढो; duplicates: डुप्लिकेट; photos: फोटो, तस्वीरें; old: पुरानी, पुराने; blurry: धुंधली; temp: अस्थायी; cache: कैश; space: जगह, स्पेस; files: फाइलें, फाइल, फ़ाइलें; hidden: छिपी, छुपी; slow: धीमा; help: मदद; chrome: क्रोम; google: गूगल; netflix: नेटफ्लिक्स; valorant: वैलोरेंट",
    // Chinese
    "clean: 清理, 清除, 清空, 清洁, 清潔; uninstall: 卸载, 解除安装, 解除安裝, 卸載, 移除程序; delete: 删除, 刪除, 删掉, 刪掉, 移除, 去掉; everything: 所有, 全部, 一切; except: 除了, 除; not: 不要, 别, 別; unwanted: 我不想要, 不需要, 不想要, 不用了; and: 和, 以及, 与; apps: 应用, 软件, 程序, 應用, 軟體; \
     find: 查找, 寻找, 找出, 搜索, 找; duplicates: 重复, 重複; photos: 照片, 图片, 圖片; old: 旧, 舊; blurry: 模糊; temp: 临时, 臨時; cache: 缓存, 快取; space: 空间, 空間; browsers: 浏览器; recycle bin: 回收站, 資源回收筒; files: 文件, 檔案; named: 名为, 叫做; unused: 未使用, 不用的; hidden: 隐藏, 隱藏; \
     slow: 很慢, 太慢, 卡顿; help: 帮助, 幫助; update: 更新; games: 游戏, 遊戲; chrome: 谷歌浏览器; google: 谷歌; valorant: 无畏契约, 特戰英豪; netflix: 奈飞, 網飛",
    // Japanese
    "clean: 掃除, きれいにして, クリーンアップ, 空にして; uninstall: アンインストール; delete: 削除, 消して, 消す, 取り除いて; everything: すべて, 全て, ぜんぶ; except: 以外, を除いて; notclause: しないで, 消さないで; unwanted: いらない, 要らない, 必要ない; and: と; apps: アプリ, ソフト; find: 探して, 見つけて, 検索; \
     photos: 写真, 画像; old: 古い; blurry: ぼやけた, ピンぼけ; temp: 一時; cache: キャッシュ; space: 容量; browsers: ブラウザ; recycle bin: ゴミ箱, ごみ箱; files: ファイル; named: という名前; unused: 使っていない, 未使用; hidden: 隠し, 隠れた; slow: 遅い, 重い; help: ヘルプ, 助けて; games: ゲーム; chrome: クローム; google: グーグル; steam: スチーム; valorant: ヴァロラント; netflix: ネットフリックス",
    // Korean
    "clean: 청소, 정리, 비워; uninstall: 제거, 언인스톨; delete: 삭제, 지워; everything: 모든, 모두, 전부; except: 제외, 빼고; notclause: 하지마, 하지 마, 지우지 마; unwanted: 필요 없어, 필요없어; and: 그리고; apps: 앱, 프로그램; find: 찾아; duplicates: 중복; photos: 사진; old: 오래된; blurry: 흐린, 흐릿한; \
     temp: 임시; cache: 캐시; space: 공간, 용량; browsers: 브라우저; recycle bin: 휴지통; files: 파일; named: 이름이; unused: 안 쓰는, 사용하지 않는; hidden: 숨겨진, 숨김; slow: 느려; help: 도움말, 도와줘; update: 업데이트; games: 게임; chrome: 크롬; google: 구글; steam: 스팀; discord: 디스코드; valorant: 발로란트; netflix: 넷플릭스",
    // Everyday English that means one of the words above
    "uninstall: unistall, uninstal, deinstall, unistal; delete: yeet, nuke, obliterate, ditch, scrap, bin off",
];

/// Scripts written without spaces between words.
fn joined(c: char) -> bool {
    matches!(c, '\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FFEF}')
}

fn fold(c: char) -> &'static str {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' | 'ą' => "a",
        'é' | 'è' | 'ê' | 'ë' | 'ę' => "e",
        'í' | 'ì' | 'î' | 'ï' | 'ı' => "i",
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'ø' => "o",
        'ú' | 'ù' | 'û' | 'ü' => "u",
        'ç' | 'ć' | 'č' => "c",
        'ñ' | 'ń' => "n",
        'ś' | 'ş' | 'š' => "s",
        'ź' | 'ż' | 'ž' => "z",
        'ł' => "l",
        'ğ' => "g",
        'ß' => "ss",
        _ => "",
    }
}

fn plain(s: &str) -> String {
    s.chars().fold(String::new(), |mut o, c| {
        match fold(c) {
            "" => o.push(c),
            f => o += f,
        }
        o
    })
}

struct Book {
    /// Words and phrases separated by spaces, with the most words any phrase has.
    spaced: HashMap<String, &'static str>,
    longest: usize,
    /// Longest first, so a phrase wins over a word inside it.
    joined: Vec<(&'static str, &'static str)>,
}

fn book() -> &'static Book {
    static BOOK: OnceLock<Book> = OnceLock::new();
    BOOK.get_or_init(|| {
        let mut b = Book { spaced: HashMap::new(), longest: 1, joined: vec![] };
        for entry in WORDS.iter().flat_map(|l| l.split(';')) {
            let Some((english, words)) = entry.split_once(':') else { continue };
            for w in words.split(',').map(str::trim).filter(|w| !w.is_empty()) {
                if w.chars().any(joined) {
                    b.joined.push((w, english.trim()));
                    continue;
                }
                let split = split(w);
                b.longest = b.longest.max(split.len());
                // People often type without accents. Very short words would then clash with English ones.
                let bare = plain(&split.join(" "));
                if bare.len() >= 4 && !crate::names::common(&bare) && !["cache", "caches"].contains(&bare.as_str()) {
                    b.spaced.entry(bare).or_insert(english.trim());
                }
                b.spaced.insert(split.join(" "), english.trim());
            }
        }
        b.joined.sort_by_key(|w| std::cmp::Reverse(w.0.chars().count()));
        b
    })
}

fn split(s: &str) -> Vec<String> {
    s.split(|c: char| c.is_whitespace() || c == '\'').filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// True for words that are Broom's own English, or too ordinary in English to translate.
fn english_already(w: &str) -> bool {
    ["share", "leeg", "nu", "y", "e", "i", "en", "et", "do", "da", "de", "ta", "ara"].contains(&w)
}

/// Rewrites a request in plain English words. Names and unknown words stay as typed.
pub fn english(text: &str) -> String {
    let b = book();
    let mut t = text.to_lowercase().replace(['’', 'ʼ', '`'], "'").replace(['。', '，', '、', '؟', '،', '¿', '¡', '！', '？'], " . ");
    if t.chars().any(joined) {
        for (w, english) in &b.joined {
            if t.contains(w) {
                t = t.replace(w, &format!(" {english} "));
            }
        }
        // What's left is mostly grammar around the words. Keep it apart from names such as "steam을".
        let mut out = String::new();
        for c in t.chars() {
            if joined(c) != out.chars().last().is_some_and(joined) {
                out.push(' ');
            }
            out.push(c);
        }
        t = out;
    }
    // Decided once for the whole request: one foreign word may just be a name.
    let words: Vec<&str> = t.split_whitespace().collect();
    let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '%').to_string();
    let foreign = words.iter().any(|w| {
        let w = bare(w);
        !english_already(&w) && b.spaced.contains_key(&w) && w != "nuke"
    }) || t.chars().any(|c| matches!(c, '\u{0400}'..='\u{0DFF}'));
    let mut out: Vec<String> = vec![];
    let mut at = 0;
    'words: while at < words.len() {
        for n in (1..=b.longest.min(words.len() - at)).rev() {
            let phrase = words[at..at + n].iter().flat_map(|w| split(w)).collect::<Vec<_>>().join(" ");
            let end = phrase.trim_end_matches([',', '.', '!', '?', ';', ':']);
            let phrase = end.trim_start_matches(['"', '(', '.', ',']);
            if n == 1 && english_already(phrase) && !foreign {
                continue;
            }
            if let Some(e) = b.spaced.get(phrase).or_else(|| b.spaced.get(&plain(phrase))) {
                out.push(e.to_string());
                if words[at + n - 1].ends_with(['.', '!', '?', ';']) {
                    out.push(".".into());
                }
                at += n;
                continue 'words;
            }
        }
        out.push(words[at].to_string());
        at += 1;
    }
    // German, Dutch, Japanese and Korean put "not" at the end, so it covers the whole sentence.
    let t = out.join(" ");
    if !t.contains("notclause") {
        return t;
    }
    t.split(" . ").map(|s| if s.contains("notclause") { format!("not {}", s.replace("notclause", " ")) } else { s.to_string() }).collect::<Vec<_>>().join(" . ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_is_left_alone() {
        for t in ["clean everything except chrome", "find really old screenshots", "delete node_modules", "share my files", "call me boss", "go and clean it", "what do i do", "clear %temp%"] {
            assert_eq!(english(t), t);
        }
    }

    #[test]
    fn other_languages_become_english_words() {
        for (t, want) in [
            ("Desinstala Valorant, por favor", "uninstall valorant, por favor"),
            ("supprime tout sauf chrome", "delete everything except chrome"),
            ("lösche chrome nicht", "not delete chrome"),
            ("losche temporare dateien", "delete temp files"),
            ("удали хром", "delete chrome"),
            ("크롬을 삭제해줘", "chrome 을 delete 해줘"),
            ("卸载谷歌浏览器", "uninstall chrome"),
            ("steamをアンインストールして", "steam を uninstall して"),
            ("abeg comot valorant", "abeg uninstall valorant"),
        ] {
            assert_eq!(english(t).split_whitespace().filter(|w| *w != ".").collect::<Vec<_>>().join(" "), want, "{t}");
        }
    }
}
