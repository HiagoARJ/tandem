//! Formatação de números, moedas, durações e datas em pt-BR.

/// Separa milhares com ponto: 1234567 -> "1.234.567".
pub fn int(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Número decimal com vírgula e `dec` casas, sem zeros à direita desnecessários.
pub fn dec(x: f64, dec: usize) -> String {
    let s = format!("{:.*}", dec, x);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    let (int_part, frac) = match s.split_once('.') {
        Some((a, b)) => (a.to_string(), Some(b.to_string())),
        None => (s, None),
    };
    let neg = int_part.starts_with('-');
    let digits = int_part.trim_start_matches('-');
    let grouped = digits.parse::<u64>().map(int).unwrap_or_else(|_| digits.to_string());
    let mut out = if neg { format!("-{grouped}") } else { grouped };
    if let Some(f) = frac {
        out.push(',');
        out.push_str(&f);
    }
    out
}

/// Compacto: 950 -> "950", 12_300 -> "12,3k", 4_560_000 -> "4,56M", 1,2B...
pub fn compact(x: f64) -> String {
    let a = x.abs();
    let (v, suf) = if a >= 1e9 {
        (x / 1e9, "B")
    } else if a >= 1e6 {
        (x / 1e6, "M")
    } else if a >= 1e3 {
        (x / 1e3, "k")
    } else {
        return dec(x, if a < 10.0 && a.fract() != 0.0 { 1 } else { 0 });
    };
    let places = if v.abs() >= 100.0 { 0 } else if v.abs() >= 10.0 { 1 } else { 2 };
    format!("{}{suf}", dec(v, places))
}

pub fn compact_u(n: u64) -> String {
    compact(n as f64)
}

/// "87%" / "87,5%".
pub fn pct(x: f64) -> String {
    format!("{}%", dec(x, if x.abs() < 10.0 { 1 } else { 0 }))
}

/// Razão 0..1 -> "%".
pub fn ratio(x: f64) -> String {
    format!("{}%", dec(x * 100.0, 1))
}

/// "US$ 1.234,56".
pub fn usd(x: f64) -> String {
    format!("US$ {}", fixed2(x))
}

/// Moeda pelo código: "R$ 12,00", "US$ 3,50", "EUR 1,00".
pub fn money(x: f64, currency: &str) -> String {
    let sym = match currency {
        "BRL" => "R$",
        "USD" => "US$",
        "EUR" => "€",
        c => c,
    };
    format!("{sym} {}", fixed2(x))
}

/// Duas casas fixas: 3.5 -> "3,50".
fn fixed2(x: f64) -> String {
    let s = format!("{:.2}", x);
    let (a, b) = s.split_once('.').unwrap_or((&s, "00"));
    let neg = a.starts_with('-');
    let g = a.trim_start_matches('-').parse::<u64>().map(int).unwrap_or_default();
    format!("{}{g},{b}", if neg { "-" } else { "" })
}

/// Unix (s) -> `Date` local.
fn date(ts: i64) -> js_sys::Date {
    js_sys::Date::new(&((ts as f64) * 1000.0).into())
}

const DIAS: [&str; 7] = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];
pub const DIAS_SEG: [&str; 7] = ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"];

/// "09/11 14:10".
pub fn day_time(ts: i64) -> String {
    let d = date(ts);
    format!("{:02}/{:02} {:02}:{:02}", d.get_date(), d.get_month() + 1, d.get_hours(), d.get_minutes())
}

/// "14:10".
pub fn time(ts: i64) -> String {
    let d = date(ts);
    format!("{:02}:{:02}", d.get_hours(), d.get_minutes())
}

/// "09/11/2026".
pub fn day(ts: i64) -> String {
    let d = date(ts);
    format!("{:02}/{:02}/{}", d.get_date(), d.get_month() + 1, d.get_full_year())
}

/// Hora do reset em texto curto: "14:10" (hoje), "ter 22:00" (esta semana), "12/11 22:00".
pub fn when(ms: f64) -> String {
    let d = js_sys::Date::new(&ms.into());
    let now = js_sys::Date::new_0();
    let midnight = |x: &js_sys::Date| {
        let m = js_sys::Date::new(&x.get_time().into());
        m.set_hours(0);
        m.set_minutes(0);
        m.set_seconds(0);
        m.set_milliseconds(0);
        m.get_time()
    };
    let days = ((midnight(&d) - midnight(&now)) / 86_400_000.0).round() as i64;
    let hm = format!("{:02}:{:02}", d.get_hours(), d.get_minutes());
    match days {
        0 => hm,
        1 => format!("amanhã {hm}"),
        2..=6 => format!("{} {hm}", DIAS[d.get_day() as usize]),
        _ => format!("{:02}/{:02} {hm}", d.get_date(), d.get_month() + 1),
    }
}

/// Rótulo curto do eixo X conforme a granularidade.
pub fn axis_label(ts: i64, gran: &str) -> String {
    let d = date(ts);
    match gran {
        "hour" => format!("{:02}h", d.get_hours()),
        "month" => {
            const M: [&str; 12] = ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];
            format!("{}/{:02}", M[d.get_month() as usize], d.get_full_year() % 100)
        }
        _ => format!("{:02}/{:02}", d.get_date(), d.get_month() + 1),
    }
}

/// Rótulo completo de um bucket (tooltip).
pub fn bucket_label(ts: i64, gran: &str) -> String {
    let d = date(ts);
    let dia = DIAS[d.get_day() as usize];
    match gran {
        "hour" => format!("{dia}, {:02}/{:02} {:02}:00–{:02}:59", d.get_date(), d.get_month() + 1, d.get_hours(), d.get_hours()),
        "week" => format!("semana de {}", day(ts)),
        "month" => axis_label(ts, gran),
        _ => format!("{dia}, {}", day(ts)),
    }
}

/// Nome curto de um modelo: "claude-opus-5-5-20261001" -> "opus-5-5".
pub fn model(m: &str) -> String {
    let m = m.strip_prefix("claude-").unwrap_or(m);
    // Tira sufixo de data (8 dígitos).
    match m.rsplit_once('-') {
        Some((a, b)) if b.len() == 8 && b.chars().all(|c| c.is_ascii_digit()) => a.to_string(),
        _ => m.to_string(),
    }
}

/// Última parte de um caminho.
pub fn base(p: &str) -> String {
    p.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().filter(|s| !s.is_empty()).unwrap_or(p).to_string()
}
