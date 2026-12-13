//! "Pular abertura": tempos de abertura/encerramento do AniSkip (API pública,
//! por ID do MAL + episódio), usados quando o arquivo não tem capítulos.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipInterval {
    /// "op" (abertura) ou "ed" (encerramento)
    pub kind: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Deserialize)]
struct AniSkipResponse {
    #[serde(default)]
    found: bool,
    #[serde(default)]
    results: Vec<AniSkipResult>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AniSkipResult {
    interval: AniSkipInterval,
    skip_type: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AniSkipInterval {
    start_time: f64,
    end_time: f64,
}

pub fn parse_aniskip(json: &str) -> Vec<SkipInterval> {
    let Ok(resp) = serde_json::from_str::<AniSkipResponse>(json) else {
        return Vec::new();
    };
    if !resp.found {
        return Vec::new();
    }
    resp.results
        .into_iter()
        .filter(|r| (r.skip_type == "op" || r.skip_type == "ed") && r.interval.end_time > r.interval.start_time)
        .map(|r| SkipInterval { kind: r.skip_type, start: r.interval.start_time, end: r.interval.end_time })
        .collect()
}

/// Busca OP/ED. Falha de rede ou episódio sem dados = lista vazia.
pub async fn fetch_skip_times(client: &reqwest::Client, mal_id: u64, episode: u32, duration: f64) -> Vec<SkipInterval> {
    let url = format!(
        "https://api.aniskip.com/v2/skip-times/{mal_id}/{episode}?types=op&types=ed&episodeLength={}",
        duration.round() as u64
    );
    let Ok(resp) = client.get(&url).timeout(std::time::Duration::from_secs(6)).send().await else {
        return Vec::new();
    };
    match resp.text().await {
        Ok(body) => parse_aniskip(&body),
        Err(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aniskip_parses_op_and_ed() {
        let body = r#"{"found":true,"results":[
            {"interval":{"startTime":85.2,"endTime":175.1},"skipType":"op","skipId":"x","episodeLength":1420},
            {"interval":{"startTime":1300.0,"endTime":1389.5},"skipType":"ed","skipId":"y","episodeLength":1420},
            {"interval":{"startTime":1.0,"endTime":2.0},"skipType":"recap","skipId":"z","episodeLength":1420}
        ],"message":"ok","statusCode":200}"#;
        assert_eq!(
            parse_aniskip(body),
            vec![
                SkipInterval { kind: "op".into(), start: 85.2, end: 175.1 },
                SkipInterval { kind: "ed".into(), start: 1300.0, end: 1389.5 },
            ]
        );
        assert!(parse_aniskip(r#"{"found":false,"results":[]}"#).is_empty());
        assert!(parse_aniskip("não é json").is_empty());
    }
}
