//! The names and the default forms of dates and times in the languages in which Word for Windows
//! was seen to write them: the names of the months and the days, long and short, the form of a
//! date and of a time without a picture, and the halves of the day.

/// The names of the months and the days in a language.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Names {
    /// The months, from January.
    pub(super) months: [&'static str; 12],
    /// The months after the number of a day, where the language has another form for them.
    pub(super) after_day: Option<[&'static str; 12]>,
    /// The short names of the months.
    pub(super) short_months: [&'static str; 12],
    /// The days, from Sunday.
    pub(super) days: [&'static str; 7],
    /// The short names of the days.
    pub(super) short_days: [&'static str; 7],
}

impl Names {
    /// Whether the picture `rest` starts with a day that the language writes in a form of its own
    /// on the first of a month: in French, a `d` with one space and the month's full name after
    /// it.
    pub(super) fn writes_first_day(&self, rest: &[char]) -> bool {
        *self == FR_FR && rest.starts_with(&['d', ' ', 'M', 'M', 'M', 'M'])
    }
}

/// How dates and times are written in a language (**Date language**).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DateLanguage {
    /// The language's tag, such as `de-DE`.
    tag: &'static str,
    /// The names of its months and days.
    pub(super) names: &'static Names,
    /// The picture of a `DATE` field without one.
    pub(super) date: &'static str,
    /// The picture of a `TIME` field without one.
    pub(super) time: &'static str,
    /// The morning and the afternoon in a picture, each empty where the language names none.
    pub(super) halves: [&'static str; 2],
    /// The morning and the afternoon of a `TIME` field without a picture.
    pub(super) time_halves: [&'static str; 2],
}

/// The language of the tag `tag`, with its names, the pictures of its dates and times and its
/// halves of the day, in a picture and in a time without one.
const fn language(
    tag: &'static str,
    names: &'static Names,
    (date, time): (&'static str, &'static str),
    (halves, time_halves): ([&'static str; 2], [&'static str; 2]),
) -> DateLanguage {
    DateLanguage {
        tag,
        names,
        date,
        time,
        halves,
        time_halves,
    }
}

impl DateLanguage {
    /// English of the United States.
    pub(crate) const ENGLISH: &'static Self = &language(
        "en-US",
        &ENGLISH,
        ("M/d/yyyy", "h:mm am/pm"),
        (["AM", "PM"], ["AM", "PM"]),
    );

    /// How the language of the tag `tag` writes dates: the language of that tag, or else the
    /// first of the same language in another region, with Chinese by its script. A language that
    /// is not here writes them in English.
    pub(crate) fn of_tag(tag: &str) -> &'static Self {
        let tag = crate::blank::EastAsianDefaults::of_tag(tag).map_or(tag, |east| east.tag());
        let primary = |tag: &str| tag.split('-').next().unwrap_or("").to_ascii_lowercase();
        let wanted = primary(tag);
        LANGUAGES
            .iter()
            .find(|language| language.tag.eq_ignore_ascii_case(tag))
            .or_else(|| {
                LANGUAGES
                    .iter()
                    .find(|language| primary(language.tag) == wanted)
            })
            .unwrap_or(Self::ENGLISH)
    }

    /// The tag with a region of the language `language`, given without one, such as `de-DE` of
    /// `de`, or none for a language that is not here.
    pub(crate) fn tag_with_region(language: &str) -> Option<&'static str> {
        LANGUAGES.iter().map(|known| known.tag).find(|tag| {
            tag.split_once('-')
                .is_some_and(|(primary, _)| primary.eq_ignore_ascii_case(language))
        })
    }
}

const ENGLISH: Names = Names {
    months: [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ],
    after_day: None,
    short_months: [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ],
    days: [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ],
    short_days: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
};

const ENGLISH_SEPT: Names = Names {
    months: [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ],
    after_day: None,
    short_months: [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sept", "Oct", "Nov", "Dec",
    ],
    days: [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ],
    short_days: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
};

const DE_DE: Names = Names {
    months: [
        "Januar",
        "Februar",
        "März",
        "April",
        "Mai",
        "Juni",
        "Juli",
        "August",
        "September",
        "Oktober",
        "November",
        "Dezember",
    ],
    after_day: None,
    short_months: [
        "Jan", "Feb", "Mrz", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez",
    ],
    days: [
        "Sonntag",
        "Montag",
        "Dienstag",
        "Mittwoch",
        "Donnerstag",
        "Freitag",
        "Samstag",
    ],
    short_days: ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"],
};

const DE_AT: Names = Names {
    months: [
        "Jänner",
        "Februar",
        "März",
        "April",
        "Mai",
        "Juni",
        "Juli",
        "August",
        "September",
        "Oktober",
        "November",
        "Dezember",
    ],
    after_day: None,
    short_months: [
        "Jän", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez",
    ],
    days: [
        "Sonntag",
        "Montag",
        "Dienstag",
        "Mittwoch",
        "Donnerstag",
        "Freitag",
        "Samstag",
    ],
    short_days: ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"],
};

const DE_CH: Names = Names {
    months: [
        "Januar",
        "Februar",
        "März",
        "April",
        "Mai",
        "Juni",
        "Juli",
        "August",
        "September",
        "Oktober",
        "November",
        "Dezember",
    ],
    after_day: None,
    short_months: [
        "Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez",
    ],
    days: [
        "Sonntag",
        "Montag",
        "Dienstag",
        "Mittwoch",
        "Donnerstag",
        "Freitag",
        "Samstag",
    ],
    short_days: ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"],
};

const FR_FR: Names = Names {
    months: [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ],
    after_day: None,
    short_months: [
        "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.",
        "déc.",
    ],
    days: [
        "dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi",
    ],
    short_days: ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."],
};

const ES_ES: Names = Names {
    months: [
        "enero",
        "febrero",
        "marzo",
        "abril",
        "mayo",
        "junio",
        "julio",
        "agosto",
        "septiembre",
        "octubre",
        "noviembre",
        "diciembre",
    ],
    after_day: None,
    short_months: [
        "ene.", "feb.", "mar.", "abr.", "may.", "jun.", "jul.", "ago.", "sep.", "oct.", "nov.",
        "dic.",
    ],
    days: [
        "domingo",
        "lunes",
        "martes",
        "miércoles",
        "jueves",
        "viernes",
        "sábado",
    ],
    short_days: ["do.", "lu.", "ma.", "mi.", "ju.", "vi.", "sá."],
};

const ES_MX: Names = Names {
    months: [
        "enero",
        "febrero",
        "marzo",
        "abril",
        "mayo",
        "junio",
        "julio",
        "agosto",
        "septiembre",
        "octubre",
        "noviembre",
        "diciembre",
    ],
    after_day: None,
    short_months: [
        "ene.", "feb.", "mar.", "abr.", "may.", "jun.", "jul.", "ago.", "sep.", "oct.", "nov.",
        "dic.",
    ],
    days: [
        "domingo",
        "lunes",
        "martes",
        "miércoles",
        "jueves",
        "viernes",
        "sábado",
    ],
    short_days: ["dom.", "lun.", "mar.", "mié.", "jue.", "vie.", "sáb."],
};

const IT_IT: Names = Names {
    months: [
        "gennaio",
        "febbraio",
        "marzo",
        "aprile",
        "maggio",
        "giugno",
        "luglio",
        "agosto",
        "settembre",
        "ottobre",
        "novembre",
        "dicembre",
    ],
    after_day: None,
    short_months: [
        "gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic",
    ],
    days: [
        "domenica",
        "lunedì",
        "martedì",
        "mercoledì",
        "giovedì",
        "venerdì",
        "sabato",
    ],
    short_days: ["dom", "lun", "mar", "mer", "gio", "ven", "sab"],
};

const PT_BR: Names = Names {
    months: [
        "janeiro",
        "fevereiro",
        "março",
        "abril",
        "maio",
        "junho",
        "julho",
        "agosto",
        "setembro",
        "outubro",
        "novembro",
        "dezembro",
    ],
    after_day: None,
    short_months: [
        "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
    ],
    days: [
        "domingo",
        "segunda-feira",
        "terça-feira",
        "quarta-feira",
        "quinta-feira",
        "sexta-feira",
        "sábado",
    ],
    short_days: ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"],
};

const NL_NL: Names = Names {
    months: [
        "januari",
        "februari",
        "maart",
        "april",
        "mei",
        "juni",
        "juli",
        "augustus",
        "september",
        "oktober",
        "november",
        "december",
    ],
    after_day: None,
    short_months: [
        "jan", "feb", "mrt", "apr", "mei", "jun", "jul", "aug", "sep", "okt", "nov", "dec",
    ],
    days: [
        "zondag",
        "maandag",
        "dinsdag",
        "woensdag",
        "donderdag",
        "vrijdag",
        "zaterdag",
    ],
    short_days: ["zo", "ma", "di", "wo", "do", "vr", "za"],
};

const PL_PL: Names = Names {
    months: [
        "styczeń",
        "luty",
        "marzec",
        "kwiecień",
        "maj",
        "czerwiec",
        "lipiec",
        "sierpień",
        "wrzesień",
        "październik",
        "listopad",
        "grudzień",
    ],
    after_day: Some([
        "stycznia",
        "lutego",
        "marca",
        "kwietnia",
        "maja",
        "czerwca",
        "lipca",
        "sierpnia",
        "września",
        "października",
        "listopada",
        "grudnia",
    ]),
    short_months: [
        "sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru",
    ],
    days: [
        "niedziela",
        "poniedziałek",
        "wtorek",
        "środa",
        "czwartek",
        "piątek",
        "sobota",
    ],
    short_days: ["niedz.", "pon.", "wt.", "śr.", "czw.", "pt.", "sob."],
};

const RU_RU: Names = Names {
    months: [
        "январь",
        "февраль",
        "март",
        "апрель",
        "май",
        "июнь",
        "июль",
        "август",
        "сентябрь",
        "октябрь",
        "ноябрь",
        "декабрь",
    ],
    after_day: Some([
        "января",
        "февраля",
        "марта",
        "апреля",
        "мая",
        "июня",
        "июля",
        "августа",
        "сентября",
        "октября",
        "ноября",
        "декабря",
    ]),
    short_months: [
        "янв", "фев", "мар", "апр", "май", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
    ],
    days: [
        "воскресенье",
        "понедельник",
        "вторник",
        "среда",
        "четверг",
        "пятница",
        "суббота",
    ],
    short_days: ["вс", "пн", "вт", "ср", "чт", "пт", "сб"],
};

const TR_TR: Names = Names {
    months: [
        "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
        "Kasım", "Aralık",
    ],
    after_day: None,
    short_months: [
        "Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara",
    ],
    days: [
        "Pazar",
        "Pazartesi",
        "Salı",
        "Çarşamba",
        "Perşembe",
        "Cuma",
        "Cumartesi",
    ],
    short_days: ["Paz", "Pzt", "Sal", "Çar", "Per", "Cum", "Cmt"],
};

const ID_ID: Names = Names {
    months: [
        "Januari",
        "Februari",
        "Maret",
        "April",
        "Mei",
        "Juni",
        "Juli",
        "Agustus",
        "September",
        "Oktober",
        "November",
        "Desember",
    ],
    after_day: None,
    short_months: [
        "Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des",
    ],
    days: [
        "Minggu", "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu",
    ],
    short_days: ["Min", "Sen", "Sel", "Rab", "Kam", "Jum", "Sab"],
};

// Windows and Word write the tones of these names as characters of their own after the vowel.
const VI_VN: Names = Names {
    months: [
        "Tha\u{301}ng Giêng",
        "Tha\u{301}ng Hai",
        "Tha\u{301}ng Ba",
        "Tha\u{301}ng Tư",
        "Tha\u{301}ng Năm",
        "Tha\u{301}ng Sa\u{301}u",
        "Tha\u{301}ng Ba\u{309}y",
        "Tha\u{301}ng Ta\u{301}m",
        "Tha\u{301}ng Chi\u{301}n",
        "Tha\u{301}ng Mươ\u{300}i",
        "Tha\u{301}ng Mươ\u{300}i Mô\u{323}t",
        "Tha\u{301}ng Mươ\u{300}i Hai",
    ],
    after_day: None,
    short_months: [
        "Thg1", "Thg2", "Thg3", "Thg4", "Thg5", "Thg6", "Thg7", "Thg8", "Thg9", "Thg10", "Thg11",
        "Thg12",
    ],
    days: [
        "Chu\u{309} Nhâ\u{323}t",
        "Thư\u{301} Hai",
        "Thư\u{301} Ba",
        "Thư\u{301} Tư",
        "Thư\u{301} Năm",
        "Thư\u{301} Sa\u{301}u",
        "Thư\u{301} Ba\u{309}y",
    ],
    short_days: ["CN", "T2", "T3", "T4", "T5", "T6", "T7"],
};

const JA_JP: Names = Names {
    months: [
        "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
    ],
    after_day: None,
    short_months: [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12",
    ],
    days: [
        "日曜日",
        "月曜日",
        "火曜日",
        "水曜日",
        "木曜日",
        "金曜日",
        "土曜日",
    ],
    short_days: ["日", "月", "火", "水", "木", "金", "土"],
};

const ZH_CN: Names = Names {
    months: [
        "一月",
        "二月",
        "三月",
        "四月",
        "五月",
        "六月",
        "七月",
        "八月",
        "九月",
        "十月",
        "十一月",
        "十二月",
    ],
    after_day: None,
    short_months: [
        "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
    ],
    days: [
        "星期日",
        "星期一",
        "星期二",
        "星期三",
        "星期四",
        "星期五",
        "星期六",
    ],
    short_days: ["周日", "周一", "周二", "周三", "周四", "周五", "周六"],
};

const ZH_TW: Names = Names {
    months: [
        "一月",
        "二月",
        "三月",
        "四月",
        "五月",
        "六月",
        "七月",
        "八月",
        "九月",
        "十月",
        "十一月",
        "十二月",
    ],
    after_day: None,
    short_months: [
        "一月",
        "二月",
        "三月",
        "四月",
        "五月",
        "六月",
        "七月",
        "八月",
        "九月",
        "十月",
        "十一月",
        "十二月",
    ],
    days: [
        "星期日",
        "星期一",
        "星期二",
        "星期三",
        "星期四",
        "星期五",
        "星期六",
    ],
    short_days: ["週日", "週一", "週二", "週三", "週四", "週五", "週六"],
};

const KO_KR: Names = Names {
    months: [
        "1월", "2월", "3월", "4월", "5월", "6월", "7월", "8월", "9월", "10월", "11월", "12월",
    ],
    after_day: None,
    short_months: [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12",
    ],
    days: [
        "일요일",
        "월요일",
        "화요일",
        "수요일",
        "목요일",
        "금요일",
        "토요일",
    ],
    short_days: ["일", "월", "화", "수", "목", "금", "토"],
};

const SV_SE: Names = Names {
    months: [
        "januari",
        "februari",
        "mars",
        "april",
        "maj",
        "juni",
        "juli",
        "augusti",
        "september",
        "oktober",
        "november",
        "december",
    ],
    after_day: None,
    short_months: [
        "jan", "feb", "mar", "apr", "maj", "jun", "jul", "aug", "sep", "okt", "nov", "dec",
    ],
    days: [
        "söndag", "måndag", "tisdag", "onsdag", "torsdag", "fredag", "lördag",
    ],
    short_days: ["sön", "mån", "tis", "ons", "tor", "fre", "lör"],
};

const DA_DK: Names = Names {
    months: [
        "januar",
        "februar",
        "marts",
        "april",
        "maj",
        "juni",
        "juli",
        "august",
        "september",
        "oktober",
        "november",
        "december",
    ],
    after_day: None,
    short_months: [
        "jan", "feb", "mar", "apr", "maj", "jun", "jul", "aug", "sep", "okt", "nov", "dec",
    ],
    days: [
        "søndag", "mandag", "tirsdag", "onsdag", "torsdag", "fredag", "lørdag",
    ],
    short_days: ["sø", "ma", "ti", "on", "to", "fr", "lø"],
};

const NB_NO: Names = Names {
    months: [
        "januar",
        "februar",
        "mars",
        "april",
        "mai",
        "juni",
        "juli",
        "august",
        "september",
        "oktober",
        "november",
        "desember",
    ],
    after_day: None,
    short_months: [
        "jan", "feb", "mar", "apr", "mai", "jun", "jul", "aug", "sep", "okt", "nov", "des",
    ],
    days: [
        "søndag", "mandag", "tirsdag", "onsdag", "torsdag", "fredag", "lørdag",
    ],
    short_days: ["søn.", "man.", "tir.", "ons.", "tor.", "fre.", "lør."],
};

const FI_FI: Names = Names {
    months: [
        "tammikuu",
        "helmikuu",
        "maaliskuu",
        "huhtikuu",
        "toukokuu",
        "kesäkuu",
        "heinäkuu",
        "elokuu",
        "syyskuu",
        "lokakuu",
        "marraskuu",
        "joulukuu",
    ],
    after_day: None,
    short_months: [
        "tammi", "helmi", "maalis", "huhti", "touko", "kesä", "heinä", "elo", "syys", "loka",
        "marras", "joulu",
    ],
    days: [
        "sunnuntai",
        "maanantai",
        "tiistai",
        "keskiviikko",
        "torstai",
        "perjantai",
        "lauantai",
    ],
    short_days: ["su", "ma", "ti", "ke", "to", "pe", "la"],
};

const CS_CZ: Names = Names {
    months: [
        "leden",
        "únor",
        "březen",
        "duben",
        "květen",
        "červen",
        "červenec",
        "srpen",
        "září",
        "říjen",
        "listopad",
        "prosinec",
    ],
    after_day: Some([
        "ledna",
        "února",
        "března",
        "dubna",
        "května",
        "června",
        "července",
        "srpna",
        "září",
        "října",
        "listopadu",
        "prosince",
    ]),
    short_months: [
        "led", "úno", "bře", "dub", "kvě", "čvn", "čvc", "srp", "zář", "říj", "lis", "pro",
    ],
    days: [
        "neděle",
        "pondělí",
        "úterý",
        "středa",
        "čtvrtek",
        "pátek",
        "sobota",
    ],
    short_days: ["ne", "po", "út", "st", "čt", "pá", "so"],
};

const HU_HU: Names = Names {
    months: [
        "január",
        "február",
        "március",
        "április",
        "május",
        "június",
        "július",
        "augusztus",
        "szeptember",
        "október",
        "november",
        "december",
    ],
    after_day: None,
    short_months: [
        "jan.", "febr.", "márc.", "ápr.", "máj.", "jún.", "júl.", "aug.", "szept.", "okt.", "nov.",
        "dec.",
    ],
    days: [
        "vasárnap",
        "hétfő",
        "kedd",
        "szerda",
        "csütörtök",
        "péntek",
        "szombat",
    ],
    short_days: ["V", "H", "K", "Sze", "Cs", "P", "Szo"],
};

const EL_GR: Names = Names {
    months: [
        "Ιανουάριος",
        "Φεβρουάριος",
        "Μάρτιος",
        "Απρίλιος",
        "Μάιος",
        "Ιούνιος",
        "Ιούλιος",
        "Αύγουστος",
        "Σεπτέμβριος",
        "Οκτώβριος",
        "Νοέμβριος",
        "Δεκέμβριος",
    ],
    after_day: Some([
        "Ιανουαρίου",
        "Φεβρουαρίου",
        "Μαρτίου",
        "Απριλίου",
        "Μαΐου",
        "Ιουνίου",
        "Ιουλίου",
        "Αυγούστου",
        "Σεπτεμβρίου",
        "Οκτωβρίου",
        "Νοεμβρίου",
        "Δεκεμβρίου",
    ]),
    short_months: [
        "Ιαν", "Φεβ", "Μαρ", "Απρ", "Μαϊ", "Ιουν", "Ιουλ", "Αυγ", "Σεπ", "Οκτ", "Νοε", "Δεκ",
    ],
    days: [
        "Κυριακή",
        "Δευτέρα",
        "Τρίτη",
        "Τετάρτη",
        "Πέμπτη",
        "Παρασκευή",
        "Σάββατο",
    ],
    short_days: ["Κυρ", "Δευ", "Τρι", "Τετ", "Πεμ", "Παρ", "Σαβ"],
};

const RO_RO: Names = Names {
    months: [
        "ianuarie",
        "februarie",
        "martie",
        "aprilie",
        "mai",
        "iunie",
        "iulie",
        "august",
        "septembrie",
        "octombrie",
        "noiembrie",
        "decembrie",
    ],
    after_day: None,
    short_months: [
        "ian.", "feb.", "mar.", "apr.", "mai", "iun.", "iul.", "aug.", "sept.", "oct.", "nov.",
        "dec.",
    ],
    days: [
        "duminică",
        "luni",
        "marți",
        "miercuri",
        "joi",
        "vineri",
        "sâmbătă",
    ],
    short_days: ["dum.", "lun.", "mar.", "mie.", "joi.", "vin.", "sâm."],
};

const UK_UA: Names = Names {
    months: [
        "січень",
        "лютий",
        "березень",
        "квітень",
        "травень",
        "червень",
        "липень",
        "серпень",
        "вересень",
        "жовтень",
        "листопад",
        "грудень",
    ],
    after_day: Some([
        "січня",
        "лютого",
        "березня",
        "квітня",
        "травня",
        "червня",
        "липня",
        "серпня",
        "вересня",
        "жовтня",
        "листопада",
        "грудня",
    ]),
    short_months: [
        "січ", "лют", "бер", "кві", "тра", "чер", "лип", "сер", "вер", "жов", "лис", "гру",
    ],
    days: [
        "неділя",
        "понеділок",
        "вівторок",
        "середа",
        "четвер",
        "п'ятниця",
        "субота",
    ],
    short_days: ["Нд", "Пн", "Вт", "Ср", "Чт", "Пт", "Сб"],
};

/// The languages, the first of each language standing for its other regions.
static LANGUAGES: [DateLanguage; 38] = [
    language(
        "en-US",
        &ENGLISH,
        ("M/d/yyyy", "h:mm am/pm"),
        (["AM", "PM"], ["AM", "PM"]),
    ),
    language(
        "en-GB",
        &ENGLISH,
        ("dd/MM/yyyy", "h:mm am/pm"),
        (["AM", "PM"], ["AM", "PM"]),
    ),
    language(
        "en-SG",
        &ENGLISH_SEPT,
        ("d/M/yyyy", "h:mm am/pm"),
        (["am", "pm"], ["am", "pm"]),
    ),
    language(
        "en-AU",
        &ENGLISH,
        ("d/MM/yyyy", "h:mm am/pm"),
        (["AM", "PM"], ["AM", "PM"]),
    ),
    language(
        "en-CA",
        &ENGLISH,
        ("yyyy-MM-dd", "h:mm am/pm"),
        (["AM", "PM"], ["AM", "PM"]),
    ),
    language(
        "en-IN",
        &ENGLISH,
        ("dd-MM-yyyy", "h:mm am/pm"),
        (["AM", "PM"], ["AM", "PM"]),
    ),
    language(
        "en-NZ",
        &ENGLISH_SEPT,
        ("d/MM/yyyy", "h:mm am/pm"),
        (["am", "pm"], ["am", "pm"]),
    ),
    language(
        "en-IE",
        &ENGLISH_SEPT,
        ("dd/MM/yyyy", "h:mm am/pm"),
        (["am", "pm"], ["am", "pm"]),
    ),
    language(
        "en-ZA",
        &ENGLISH_SEPT,
        ("yyyy/MM/dd", "h:mm am/pm"),
        (["am", "pm"], ["am", "pm"]),
    ),
    language(
        "de-DE",
        &DE_DE,
        ("dd.MM.yyyy", "h:mm am/pm"),
        (["", ""], ["", ""]),
    ),
    language(
        "de-AT",
        &DE_AT,
        ("dd.MM.yyyy", "h:mm am/pm"),
        (["AM", "PM"], ["AM", "PM"]),
    ),
    language(
        "de-CH",
        &DE_CH,
        ("dd.MM.yyyy", "h:mm am/pm"),
        (["AM", "PM"], ["AM", "PM"]),
    ),
    language(
        "fr-FR",
        &FR_FR,
        ("dd/MM/yyyy", "h:mm am/pm"),
        (["", ""], ["", ""]),
    ),
    language(
        "fr-CA",
        &FR_FR,
        ("yyyy-MM-dd", "h:mm am/pm"),
        (["", ""], ["", ""]),
    ),
    language(
        "es-ES",
        &ES_ES,
        ("dd/MM/yyyy", "h:mm am/pm"),
        (["", ""], ["", ""]),
    ),
    language(
        "es-MX",
        &ES_MX,
        ("dd/MM/yyyy", "h:mm am/pm"),
        (["a. m.", "p. m."], ["a. m.", "p. m."]),
    ),
    language(
        "it-IT",
        &IT_IT,
        ("dd/MM/yyyy", "h:mm am/pm"),
        (["", ""], ["", ""]),
    ),
    language(
        "pt-BR",
        &PT_BR,
        ("dd/MM/yyyy", "h:mm am/pm"),
        (["", ""], ["", ""]),
    ),
    language(
        "pt-PT",
        &PT_BR,
        ("dd/MM/yyyy", "h:mm am/pm"),
        (["", ""], ["", ""]),
    ),
    language(
        "nl-NL",
        &NL_NL,
        ("d-M-yyyy", "h:mm am/pm"),
        (["", ""], ["", ""]),
    ),
    language(
        "pl-PL",
        &PL_PL,
        ("d.MM.yyyy", "h:mm am/pm"),
        (["AM", "PM"], ["AM", "PM"]),
    ),
    language(
        "ru-RU",
        &RU_RU,
        ("dd.MM.yyyy", "h:mm am/pm"),
        (["", ""], ["", ""]),
    ),
    language(
        "tr-TR",
        &TR_TR,
        ("d.MM.yyyy", "h:mm am/pm"),
        (["ÖÖ", "ÖS"], ["ÖÖ", "ÖS"]),
    ),
    language(
        "id-ID",
        &ID_ID,
        ("dd/MM/yyyy", "h.mm am/pm"),
        (["AM", "PM"], ["AM", "PM"]),
    ),
    language(
        "vi-VN",
        &VI_VN,
        ("dd/MM/yyyy", "h:mm am/pm"),
        (["SA", "CH"], ["SA", "CH"]),
    ),
    language(
        "ja-JP",
        &JA_JP,
        ("yyyy/MM/dd", "am/pmh時m分"),
        (["午前", "午後"], ["午前", "午後"]),
    ),
    language(
        "zh-CN",
        &ZH_CN,
        ("yyyy/M/d", "H时m分"),
        (["上午", "下午"], ["上午", "下午"]),
    ),
    language(
        "zh-TW",
        &ZH_TW,
        ("yyyy/M/d", "h:mm am/pm"),
        (["上午", "下午"], ["am", "pm"]),
    ),
    language(
        "ko-KR",
        &KO_KR,
        ("yyyy-MM-dd", "am/pm h시 m분"),
        (["오전", "오후"], ["오전", "오후"]),
    ),
    language(
        "sv-SE",
        &SV_SE,
        ("yyyy-MM-dd", "h.mm am/pm"),
        (["", ""], ["", ""]),
    ),
    language(
        "da-DK",
        &DA_DK,
        ("dd-MM-yyyy", "h:mm am/pm"),
        (["", ""], ["", ""]),
    ),
    language(
        "nb-NO",
        &NB_NO,
        ("dd.MM.yyyy", "h:mm am/pm"),
        (["a.m.", "p.m."], ["a.m.", "p.m."]),
    ),
    language(
        "fi-FI",
        &FI_FI,
        ("d.M.yyyy", "h.mm am/pm"),
        (["ap.", "ip."], ["ap.", "ip."]),
    ),
    language(
        "cs-CZ",
        &CS_CZ,
        ("dd.MM.yyyy", "h:mm am/pm"),
        (["dop.", "odp."], ["dop.", "odp."]),
    ),
    language(
        "hu-HU",
        &HU_HU,
        ("yyyy. MM. dd.", "am/pm h:mm"),
        (["de.", "du."], ["de.", "du."]),
    ),
    language(
        "el-GR",
        &EL_GR,
        ("d/M/yyyy", "h:mm am/pm"),
        (["πμ", "μμ"], ["πμ", "μμ"]),
    ),
    language(
        "ro-RO",
        &RO_RO,
        ("dd.MM.yyyy", "h:mm am/pm"),
        (["a.m.", "p.m."], ["a.m.", "p.m."]),
    ),
    language(
        "uk-UA",
        &UK_UA,
        ("dd.MM.yyyy", "h:mm am/pm"),
        (["", ""], ["", ""]),
    ),
];
