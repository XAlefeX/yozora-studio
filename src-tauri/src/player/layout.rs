//! Geometria do player embutido: retângulo do vídeo e recortes (holes) onde os
//! controles HTML aparecem por cima da janela nativa do mpv.
//! Tudo em pixels físicos, coordenadas da área cliente da janela principal.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct HoleRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    #[serde(default)]
    pub radius: i32,
}

/// Só reposiciona/recorta a janela do vídeo quando algo mudou: cada `SetWindowRgn`
/// redesenha a janela inteira, e repetir isso durante uma busca faz a tela piscar.
pub fn layout_changed(last: Option<&(Rect, Vec<HoleRect>)>, video: &Rect, holes: &[HoleRect]) -> bool {
    match last {
        Some((v, h)) => v != video || h.as_slice() != holes,
        None => true,
    }
}

/// Converte recortes da área cliente para o espaço da janela host (origem no
/// canto do vídeo), cortando o que sai do vídeo e descartando recortes vazios.
pub fn holes_in_host_space(video: Rect, holes: &[HoleRect]) -> Vec<HoleRect> {
    holes
        .iter()
        .filter_map(|h| {
            let left = (h.x - video.x).max(0);
            let top = (h.y - video.y).max(0);
            let right = (h.x + h.w - video.x).min(video.w);
            let bottom = (h.y + h.h - video.y).min(video.h);
            if right <= left || bottom <= top {
                return None;
            }
            let (w, hh) = (right - left, bottom - top);
            Some(HoleRect { x: left, y: top, w, h: hh, radius: h.radius.clamp(0, w.min(hh) / 2) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_layout_is_not_reapplied() {
        let v = Rect { x: 0, y: 0, w: 1280, h: 720 };
        let holes = vec![HoleRect { x: 10, y: 600, w: 1260, h: 110, radius: 0 }];
        let last = Some((v, holes.clone()));
        assert!(!layout_changed(last.as_ref(), &v, &holes), "mesmo layout: não mexe na janela do vídeo");
        assert!(layout_changed(None, &v, &holes), "primeira vez aplica");
        let mut moved = holes.clone();
        moved[0].y = 590;
        assert!(layout_changed(last.as_ref(), &v, &moved), "recorte mudou");
        assert!(layout_changed(last.as_ref(), &Rect { w: 1920, ..v }, &holes), "vídeo mudou de tamanho");
        assert!(layout_changed(last.as_ref(), &v, &[]), "recorte sumiu");
    }

    #[test]
    fn holes_relative_to_host_are_clamped() {
        let video = Rect { x: 100, y: 50, w: 800, h: 450 };
        let holes = [
            // dentro: só translada
            HoleRect { x: 140, y: 400, w: 300, h: 80, radius: 12 },
            // sai pela direita e por baixo: corta
            HoleRect { x: 850, y: 480, w: 200, h: 100, radius: 0 },
            // totalmente fora: descarta
            HoleRect { x: 0, y: 0, w: 50, h: 40, radius: 0 },
        ];
        let out = holes_in_host_space(video, &holes);
        assert_eq!(
            out,
            vec![
                HoleRect { x: 40, y: 350, w: 300, h: 80, radius: 12 },
                HoleRect { x: 750, y: 430, w: 50, h: 20, radius: 0 },
            ]
        );
    }

    #[test]
    fn radius_never_exceeds_half_of_smallest_side() {
        let video = Rect { x: 0, y: 0, w: 500, h: 500 };
        let out = holes_in_host_space(video, &[HoleRect { x: 10, y: 10, w: 40, h: 20, radius: 50 }]);
        assert_eq!(out[0].radius, 10);
    }
}
