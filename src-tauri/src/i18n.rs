//! Text the back end shows the user itself: Windows notifications and the notes
//! written into a project's terminal. The frontend has its own tables
//! (`src/i18n`); errors stay English here and the frontend localizes them by code.
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};

/// The `language` setting.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// Arabic when the Windows display language is Arabic, English otherwise.
    #[default]
    System,
    En,
    Ar,
}

/// The language the interface is shown in.
#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    En,
    Ar,
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// The language a setting stands for on this machine. Debug builds can force one
/// with `OLUZA_SHELL_LANG` (`en` or `ar`); the smoke tests force `en`.
pub fn resolve(setting: Language) -> Lang {
    if let Some(forced) = forced() {
        return forced;
    }
    match setting {
        Language::En => Lang::En,
        Language::Ar => Lang::Ar,
        Language::System => system(),
    }
}

fn forced() -> Option<Lang> {
    #[cfg(debug_assertions)]
    {
        match std::env::var("OLUZA_SHELL_LANG").as_deref() {
            Ok("en") => Some(Lang::En),
            Ok("ar") => Some(Lang::Ar),
            _ => None,
        }
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

/// The Windows display language. Tests always see English, so their expected
/// text doesn't depend on the machine.
fn system() -> Lang {
    if cfg!(not(test)) && crate::platform::notifier().prefers_arabic() {
        return Lang::Ar;
    }
    Lang::En
}

/// Makes `setting` the language of the text built from now on.
pub fn apply(setting: Language) -> Lang {
    let lang = resolve(setting);
    CURRENT.store(lang as u8, Ordering::Relaxed);
    lang
}

pub fn current() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Lang::Ar,
        _ => Lang::En,
    }
}

/// One message, with what it quotes.
#[derive(Clone, Copy, Debug)]
pub enum Text<'a> {
    CpuTitle {
        name: &'a str,
    },
    CpuBody {
        limit: u32,
    },
    MemoryTitle {
        name: &'a str,
    },
    MemoryBody {
        limit: u32,
    },
    CrashTitle {
        name: &'a str,
    },
    CrashBody {
        code: u32,
    },
    Restarted {
        code: u32,
        attempt: u32,
        of: usize,
    },
    RestartFailed {
        error: &'a str,
    },
    /// The line between a session's old output and its restart in the host.
    PinnedRestart,
    /// A notification for a bell with no text.
    AttentionBell,
    /// The line between a tab's saved output and its new shell.
    RestoredOutput {
        at: &'a str,
    },
    /// The leak watch found the app's memory growing steadily.
    MemoryGrowing,
    /// An agent asks to take an action; the window isn't focused.
    McpApproval,
    /// What a paired phone did; the title is the phone's name.
    PhoneConnected,
    PhoneOpenedTerminal,
    PhoneTyping,
    PhoneAllowed,
    PhoneDenied,
    PhoneStarted {
        name: &'a str,
    },
    PhoneStopped {
        name: &'a str,
    },
    PhoneRestarted {
        name: &'a str,
    },
}

/// `text` in the current language.
pub fn tr(text: Text) -> String {
    in_lang(current(), text)
}

pub fn in_lang(lang: Lang, text: Text) -> String {
    match lang {
        Lang::En => english(text),
        Lang::Ar => arabic(text),
    }
}

fn english(text: Text) -> String {
    match text {
        Text::CpuTitle { name } => format!("{name} is using a lot of CPU"),
        Text::CpuBody { limit } => format!("At or above {limit}% for 30 seconds."),
        Text::MemoryTitle { name } => format!("{name} is using a lot of memory"),
        Text::MemoryBody { limit } => format!("At or above {limit} MB."),
        Text::CrashTitle { name } => format!("{name} stopped unexpectedly"),
        Text::CrashBody { code } => format!("It exited with code {code}."),
        Text::Restarted { code, attempt, of } => {
            format!("restarted after exit code {code} — attempt {attempt} of {of}")
        }
        Text::RestartFailed { error } => format!("could not restart: {error}"),
        Text::PinnedRestart => "Pinned: session restarted in background mode".into(),
        Text::AttentionBell => "A program in this tab needs your attention.".into(),
        Text::RestoredOutput { at } => format!("Restored output from {at}, session restarted"),
        Text::MemoryGrowing => {
            "OLUZA Shell's memory has been growing steadily. Export the data and report it.".into()
        }
        Text::McpApproval => {
            "An AI agent asks for your approval. Open OLUZA Shell to allow or deny it within 60 seconds.".into()
        }
        Text::PhoneConnected => "This phone connected to OLUZA Shell.".into(),
        Text::PhoneOpenedTerminal => "This phone opened a terminal.".into(),
        Text::PhoneTyping => "This phone can now type in a terminal.".into(),
        Text::PhoneAllowed => "This phone allowed an agent's request.".into(),
        Text::PhoneDenied => "This phone denied an agent's request.".into(),
        Text::PhoneStarted { name } => format!("This phone started {name}."),
        Text::PhoneStopped { name } => format!("This phone stopped {name}."),
        Text::PhoneRestarted { name } => format!("This phone restarted {name}."),
    }
}

fn arabic(text: Text) -> String {
    match text {
        Text::CpuTitle { name } => format!("{name} يستهلك الكثير من المعالج"),
        Text::CpuBody { limit } => format!("عند {limit}% أو أكثر لمدة 30 ثانية."),
        Text::MemoryTitle { name } => format!("{name} يستهلك الكثير من الذاكرة"),
        Text::MemoryBody { limit } => format!("عند {limit} MB أو أكثر."),
        Text::CrashTitle { name } => format!("توقف {name} بشكل غير متوقع"),
        Text::CrashBody { code } => format!("انتهى برمز الخروج {code}."),
        Text::Restarted { code, attempt, of } => {
            format!("أُعيد التشغيل بعد رمز الخروج {code} — المحاولة {attempt} من {of}")
        }
        Text::RestartFailed { error } => format!("تعذّرت إعادة التشغيل: {error}"),
        Text::PinnedRestart => "مثبّتة: أُعيد تشغيل الجلسة في وضع الخلفية".into(),
        Text::AttentionBell => "برنامج في هذا التبويب يحتاج انتباهك.".into(),
        // Written into the terminal, and xterm can't shape Arabic.
        Text::RestoredOutput { .. } => english(text),
        Text::MemoryGrowing => {
            "ذاكرة OLUZA Shell تزداد باستمرار. صدّر البيانات وأبلغ عن المشكلة.".into()
        }
        Text::McpApproval => {
            "يطلب وكيل ذكاء اصطناعي موافقتك. افتح OLUZA Shell للسماح أو الرفض خلال 60 ثانية.".into()
        }
        Text::PhoneConnected => "اتصل هذا الهاتف بـ OLUZA Shell.".into(),
        Text::PhoneOpenedTerminal => "فتح هذا الهاتف طرفية.".into(),
        Text::PhoneTyping => "يستطيع هذا الهاتف الآن الكتابة في طرفية.".into(),
        Text::PhoneAllowed => "سمح هذا الهاتف بطلب وكيل.".into(),
        Text::PhoneDenied => "رفض هذا الهاتف طلب وكيل.".into(),
        Text::PhoneStarted { name } => format!("شغّل هذا الهاتف {name}."),
        Text::PhoneStopped { name } => format!("أوقف هذا الهاتف {name}."),
        Text::PhoneRestarted { name } => format!("أعاد هذا الهاتف تشغيل {name}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_settings_resolve_to_their_language() {
        assert_eq!(resolve(Language::En), Lang::En);
        assert_eq!(resolve(Language::Ar), Lang::Ar);
        assert_eq!(resolve(Language::System), Lang::En);
        assert_eq!(serde_json::to_value(Language::System).unwrap(), "system");
        assert_eq!(serde_json::to_value(Lang::Ar).unwrap(), "ar");
    }

    #[test]
    fn every_message_has_both_languages_with_its_values() {
        let all = [
            Text::CpuTitle { name: "api" },
            Text::CpuBody { limit: 80 },
            Text::MemoryTitle { name: "api" },
            Text::MemoryBody { limit: 512 },
            Text::CrashTitle { name: "api" },
            Text::CrashBody { code: 3 },
            Text::Restarted {
                code: 3,
                attempt: 2,
                of: 5,
            },
            Text::RestartFailed { error: "boom" },
            Text::AttentionBell,
            Text::MemoryGrowing,
            Text::McpApproval,
            Text::PhoneConnected,
            Text::PhoneOpenedTerminal,
            Text::PhoneTyping,
            Text::PhoneAllowed,
            Text::PhoneDenied,
            Text::PhoneStarted { name: "api" },
            Text::PhoneStopped { name: "api" },
            Text::PhoneRestarted { name: "api" },
        ];
        for text in all {
            let (en, ar) = (in_lang(Lang::En, text), in_lang(Lang::Ar, text));
            assert_ne!(en, ar);
            assert!(ar.chars().any(|c| ('\u{0600}'..='\u{06ff}').contains(&c)));
            for value in ["api", "80", "512", "3", "boom"] {
                assert_eq!(en.contains(value), ar.contains(value), "{en} / {ar}");
            }
        }
        assert_eq!(
            in_lang(Lang::En, Text::CrashBody { code: 3 }),
            "It exited with code 3."
        );
    }

    #[test]
    fn the_restored_output_divider_is_english_in_every_language() {
        let text = Text::RestoredOutput {
            at: "2026-11-10 09:00",
        };
        let en = in_lang(Lang::En, text);
        assert_eq!(in_lang(Lang::Ar, text), en);
        assert!(en.starts_with("Restored output from 2026-11-10 09:00"));
    }
}
