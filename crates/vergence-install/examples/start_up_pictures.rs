//! Makes the pictures of the start-up screen (data/start-up): the logos, and
//! every word as a picture. Run from the top of the checkout.

use std::path::Path;

const TO: &str = "data/start-up/plymouth";

fn main() {
    let fonts = vec![std::fs::read("data/fonts/InterVariable.ttf").expect("run from the top of the checkout")];
    let put = |name: &str, svg: &[u8], wide: u32, high: u32| {
        let p = vergence_decode::decode_bytes_with(svg, Some((wide, high)), &fonts).unwrap();
        let file = Path::new(TO).join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        image::save_buffer(&file, &p.frames[0].rgba, p.width, p.height, image::ColorType::Rgba8).unwrap();
        println!("{}: {} by {}", file.display(), p.width, p.height);
    };
    let svg = |wide: u32, high: u32, what: &str| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{wide}" height="{high}" viewBox="0 0 {wide} {high}">{what}</svg>"#
        )
    };
    let words = |name: &str, size: u32, weight: u32, color: &str, said: &str| {
        let (wide, high) = (1200, size * 3 / 2);
        let said = said.replace('&', "&amp;").replace('<', "&lt;");
        // The font is drawn at its own weight here: an edge makes it bolder.
        let edge = if weight > 500 { size as f32 / 32.0 } else { 0.0 };
        let t = format!(
            r#"<text x="600" y="{}" text-anchor="middle" font-family="sans-serif" font-size="{size}" font-weight="{weight}" fill="{color}" stroke="{color}" stroke-width="{edge}">{said}</text>"#,
            size * 11 / 10
        );
        put(name, svg(wide, high, &t).as_bytes(), wide, high);
    };
    put("void.png", &std::fs::read("data/start-up/void.svg").unwrap(), 224, 224);
    put("vergence.png", &std::fs::read("data/start-up/vergence.svg").unwrap(), 256, 256);
    words("unlock.png", 40, 600, "#eef0ff", "Unlock this computer");
    words("starting.png", 40, 600, "#eef0ff", "Starting Vergence");
    words("help.png", 27, 400, "#a9b0d0", "Type the disk's password, then press Return");
    words("wrong.png", 27, 400, "#f0a493", "That did not open the disk. Try again, or use the recovery key.");
    for (name, edge) in [("field.png", "#8fa9ff"), ("field-wrong.png", "#e07f6a")] {
        let r = format!(
            r##"<rect x="2" y="2" width="516" height="70" rx="18" fill="#ffffff" fill-opacity=".08" stroke="{edge}" stroke-width="3"/>"##
        );
        put(name, svg(520, 74, &r).as_bytes(), 520, 74);
    }
    put("dot.png", svg(16, 16, r##"<circle cx="8" cy="8" r="7.5" fill="#fff"/>"##).as_bytes(), 16, 16);
    put(
        "track.png",
        svg(500, 10, r##"<rect width="500" height="10" rx="5" fill="#fff" fill-opacity=".12"/>"##).as_bytes(),
        500,
        10,
    );
    put("part.png", svg(130, 10, r##"<rect width="130" height="10" rx="5" fill="#8fa9ff"/>"##).as_bytes(), 130, 10);
    // The installer puts the one that is used beside the others, as yours.png.
    for c in vergence_dm::keyboard::LAYOUTS {
        let name = format!("../keyboards/{}{}{}.png", c.layout, if c.variant.is_empty() { "" } else { "-" }, c.variant);
        words(&name, 24, 400, "#8088a8", &format!("Keyboard: {}", c.name));
    }
}
