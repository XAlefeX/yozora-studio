//! "Melhorar imagem (Anime4K)": shaders MIT (bloc97) embutidos no exe e gravados
//! na pasta de dados na primeira vez. Modos iguais ao menu "Video FX > Anime4K" do
//! mpv do usuário (input.conf, Alt+F1..F12): A/B/C, A+A/B+B/C+A, HQ e rápido.

use std::path::Path;

macro_rules! shader {
    ($name:literal) => {
        (concat!("Anime4K_", $name, ".glsl"), include_str!(concat!("../../resources/anime4k/Anime4K_", $name, ".glsl")))
    };
}

const SHADERS: [(&str, &str); 14] = [
    shader!("Clamp_Highlights"),
    shader!("Restore_CNN_S"),
    shader!("Restore_CNN_M"),
    shader!("Restore_CNN_VL"),
    shader!("Restore_CNN_Soft_S"),
    shader!("Restore_CNN_Soft_M"),
    shader!("Restore_CNN_Soft_VL"),
    shader!("Upscale_CNN_x2_S"),
    shader!("Upscale_CNN_x2_M"),
    shader!("Upscale_CNN_x2_VL"),
    shader!("Upscale_Denoise_CNN_x2_M"),
    shader!("Upscale_Denoise_CNN_x2_VL"),
    shader!("AutoDownscalePre_x2"),
    shader!("AutoDownscalePre_x4"),
];

/// Modos oferecidos no menu do player. "light"/"strong" (nomes antigos) seguem aceitos.
pub const ANIME4K_MODES: [&str; 13] = [
    "off", "a-hq", "b-hq", "c-hq", "aa-hq", "bb-hq", "ca-hq", "a-fast", "b-fast", "c-fast", "aa-fast", "bb-fast", "ca-fast",
];

fn mode_shaders(mode: &str) -> Option<&'static [&'static str]> {
    const CL: &str = "Clamp_Highlights";
    const D2: &str = "AutoDownscalePre_x2";
    const D4: &str = "AutoDownscalePre_x4";
    Some(match mode {
        "a-hq" => &[CL, "Restore_CNN_VL", "Upscale_CNN_x2_VL", D2, D4, "Upscale_CNN_x2_M"],
        "b-hq" => &[CL, "Restore_CNN_Soft_VL", "Upscale_CNN_x2_VL", D2, D4, "Upscale_CNN_x2_M"],
        "c-hq" => &[CL, "Upscale_Denoise_CNN_x2_VL", D2, D4, "Upscale_CNN_x2_M"],
        "aa-hq" => &[CL, "Restore_CNN_VL", "Upscale_CNN_x2_VL", "Restore_CNN_M", D2, D4, "Upscale_CNN_x2_M"],
        "bb-hq" => &[CL, "Restore_CNN_Soft_VL", "Upscale_CNN_x2_VL", D2, D4, "Restore_CNN_Soft_M", "Upscale_CNN_x2_M"],
        "ca-hq" => &[CL, "Upscale_Denoise_CNN_x2_VL", D2, D4, "Restore_CNN_M", "Upscale_CNN_x2_M"],
        "a-fast" | "strong" => &[CL, "Restore_CNN_M", "Upscale_CNN_x2_M", D2, D4, "Upscale_CNN_x2_S"],
        "b-fast" => &[CL, "Restore_CNN_Soft_M", "Upscale_CNN_x2_M", D2, D4, "Upscale_CNN_x2_S"],
        "c-fast" => &[CL, "Upscale_Denoise_CNN_x2_M", D2, D4, "Upscale_CNN_x2_S"],
        "aa-fast" => &[CL, "Restore_CNN_M", "Upscale_CNN_x2_M", "Restore_CNN_S", D2, D4, "Upscale_CNN_x2_S"],
        "bb-fast" => &[CL, "Restore_CNN_Soft_M", "Upscale_CNN_x2_M", D2, D4, "Restore_CNN_Soft_S", "Upscale_CNN_x2_S"],
        "ca-fast" => &[CL, "Upscale_Denoise_CNN_x2_M", D2, D4, "Restore_CNN_S", "Upscale_CNN_x2_S"],
        "light" => &[CL, "Restore_CNN_S", "Upscale_CNN_x2_S"],
        _ => return None,
    })
}

/// Valor da propriedade `glsl-shaders` do mpv para o modo (ver `ANIME4K_MODES`),
/// gravando os arquivos em `dir` se faltarem. Lista separada por `;` (Windows).
pub fn shader_chain(mode: &str, dir: &Path) -> Result<String, String> {
    let Some(names) = mode_shaders(mode) else {
        return Ok(String::new());
    };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut paths = Vec::with_capacity(names.len());
    for name in names {
        let file = format!("Anime4K_{name}.glsl");
        let (_, body) = SHADERS.iter().find(|(f, _)| *f == file).ok_or_else(|| format!("shader {file} ausente"))?;
        let path = dir.join(&file);
        if std::fs::metadata(&path).map(|m| m.len() != body.len() as u64).unwrap_or(true) {
            std::fs::write(&path, body).map_err(|e| e.to_string())?;
        }
        paths.push(path.to_string_lossy().to_string());
    }
    Ok(paths.join(";"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anime4k_modes_build_shader_chain() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(shader_chain("off", d.path()).unwrap(), "");
        let light = shader_chain("light", d.path()).unwrap();
        assert_eq!(light.split(';').count(), 3);
        assert!(light.split(';').all(|p| Path::new(p).is_file()), "shaders gravados no disco");
        assert!(light.contains("Restore_CNN_S"));
        let strong = shader_chain("strong", d.path()).unwrap();
        assert_eq!(strong.split(';').count(), 6);
        assert!(strong.contains("Upscale_CNN_x2_M"));
    }

    /// Mesmas cadeias do input.conf do usuário (menu "Video FX > Anime4K").
    #[test]
    fn anime4k_modes_match_the_users_mpv_menu() {
        let d = tempfile::tempdir().unwrap();
        let names = |mode: &str| -> Vec<String> {
            shader_chain(mode, d.path())
                .unwrap()
                .split(';')
                .map(|p| Path::new(p).file_stem().unwrap().to_string_lossy().replace("Anime4K_", ""))
                .collect()
        };
        assert_eq!(
            names("a-hq"),
            ["Clamp_Highlights", "Restore_CNN_VL", "Upscale_CNN_x2_VL", "AutoDownscalePre_x2", "AutoDownscalePre_x4", "Upscale_CNN_x2_M"]
        );
        assert_eq!(names("b-hq")[1], "Restore_CNN_Soft_VL");
        assert_eq!(names("c-hq")[1], "Upscale_Denoise_CNN_x2_VL");
        assert_eq!(names("aa-hq").len(), 7);
        assert_eq!(names("bb-hq")[5], "Restore_CNN_Soft_M");
        assert_eq!(names("ca-hq")[4], "Restore_CNN_M");
        assert_eq!(
            names("a-fast"),
            ["Clamp_Highlights", "Restore_CNN_M", "Upscale_CNN_x2_M", "AutoDownscalePre_x2", "AutoDownscalePre_x4", "Upscale_CNN_x2_S"]
        );
        assert_eq!(names("b-fast")[1], "Restore_CNN_Soft_M");
        assert_eq!(names("c-fast")[1], "Upscale_Denoise_CNN_x2_M");
        assert_eq!(names("strong"), names("a-fast"), "configuração antiga continua valendo");
        for mode in ANIME4K_MODES {
            assert!(shader_chain(mode, d.path()).is_ok(), "modo {mode}");
        }
    }
}
