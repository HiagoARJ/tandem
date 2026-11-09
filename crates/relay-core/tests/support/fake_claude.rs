//! CLI falso para testes: reproduz uma fixture gravada por `engine_live.rs`.
//!
//! Lê `DUO_FAKE_FIXTURE` (um `.jsonl` com `{"dir":"in"|"out"|"err",...}`) em ordem:
//! - `out`: escreve a mensagem no stdout;
//! - `err`: escreve o texto no stderr;
//! - `in`: lê uma linha do stdin e exige que seja igual (como JSON) à gravada.
//!   Se divergir, escreve `MISMATCH ...` no stderr e sai com código 3.
//!
//! Os argumentos de linha de comando são ignorados. No fim, espera o stdin fechar e sai com 0,
//! como o CLI real faz.
//!
//! Opções para testar a UI à mão (o app herda as variáveis de ambiente):
//! - `DUO_FAKE_LENIENT=1`: cada `in` aceita qualquer linha (o texto digitado não precisa bater).
//!   Pedidos de controle fora do roteiro (set_model, interrupt...) recebem `success` na hora.
//! - `DUO_FAKE_DELAY_MS=<n>`: espera `n` ms antes de cada `out` (deixa o streaming visível).

use serde_json::Value;
use std::io::{BufRead, Write};

fn main() {
    let path = std::env::var("DUO_FAKE_FIXTURE").expect("defina DUO_FAKE_FIXTURE");
    let text = std::fs::read_to_string(&path).expect("lendo fixture");
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let lenient = std::env::var("DUO_FAKE_LENIENT").is_ok_and(|v| v == "1");
    let delay = std::env::var("DUO_FAKE_DELAY_MS").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let rec: Value = serde_json::from_str(line).expect("fixture inválida");
        match rec["dir"].as_str() {
            Some("out") => {
                if delay > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                }
                writeln!(out, "{}", rec["msg"]).unwrap();
                out.flush().unwrap();
            }
            Some("err") => eprintln!("{}", rec["text"].as_str().unwrap_or("")),
            Some("in") => {
                let mut got = String::new();
                if input.read_line(&mut got).unwrap_or(0) == 0 {
                    eprintln!("MISMATCH linha {}: stdin fechou, esperava {}", n + 1, rec["msg"]);
                    std::process::exit(3);
                }
                let mut got_v: Value = serde_json::from_str(got.trim()).unwrap_or(Value::String(got.clone()));
                if lenient {
                    // Pedido de controle fora do roteiro: responde sucesso e espera a próxima linha.
                    while got_v["type"] == "control_request" && rec["msg"]["type"] != "control_request" {
                        let ok = serde_json::json!({"type":"control_response","response":{"subtype":"success","request_id":got_v["request_id"],"response":{}}});
                        writeln!(out, "{ok}").unwrap();
                        out.flush().unwrap();
                        got.clear();
                        if input.read_line(&mut got).unwrap_or(0) == 0 {
                            std::process::exit(0);
                        }
                        got_v = serde_json::from_str(got.trim()).unwrap_or(Value::String(got.clone()));
                    }
                    continue;
                }
                if got_v != rec["msg"] {
                    eprintln!("MISMATCH linha {}:\n  esperado: {}\n  recebido: {}", n + 1, rec["msg"], got_v);
                    std::process::exit(3);
                }
            }
            _ => {}
        }
    }
    // Igual ao CLI: fica vivo até o stdin fechar.
    let mut rest = String::new();
    while input.read_line(&mut rest).unwrap_or(0) > 0 {
        rest.clear();
    }
}
