use std::fmt::Write as _;

fn main() {
    glib_build_tools::compile_resources(&["data"], "data/resources.gresource.xml", "homectrl.gresource");
    // Material Design Icons (the ones Home Assistant uses by default) as symbolic icons
    // "mdi-<name>-symbolic", from data/mdi.tsv (name, SVG path).
    println!("cargo:rerun-if-changed=data/mdi.tsv");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let dir = out.join("mdi");
    std::fs::create_dir_all(&dir).expect("mdi dir");
    let mut names: Vec<String> = vec![];
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<gresources>\n  <gresource prefix=\"/com/vknxworks/HomeCtrl/icons/scalable/actions\">\n");
    for line in std::fs::read_to_string("data/mdi.tsv").expect("data/mdi.tsv").lines() {
        let Some((name, path)) = line.split_once('\t') else { continue };
        let file = format!("mdi-{name}-symbolic.svg");
        let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\"><path fill=\"#222222\" d=\"{path}\"/></svg>\n");
        std::fs::write(dir.join(&file), svg).expect("icon");
        let _ = writeln!(xml, "    <file compressed=\"true\">{file}</file>");
        names.push(format!("mdi-{name}-symbolic"));
    }
    xml.push_str("  </gresource>\n</gresources>\n");
    names.sort();
    let list: Vec<String> = names.iter().map(|n| format!("{n:?}")).collect();
    std::fs::write(out.join("mdi_names.rs"), format!("/// The bundled Material Design Icons, sorted.\npub static MDI: &[&str] = &[{}];\n", list.join(", "))).expect("names");
    let xml_path = out.join("mdi.gresource.xml");
    std::fs::write(&xml_path, xml).expect("xml");
    glib_build_tools::compile_resources(&[dir.to_str().expect("utf-8")], xml_path.to_str().expect("utf-8"), "mdi.gresource");
}
