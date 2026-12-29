use super::*;
use codexs_core::certs::{LeafSpec, ensure_local_ca, read_cert_info};
use std::fs;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "codexs-server-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn backups(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".bak-"))
        })
        .collect();
    out.sort();
    out
}

fn args(items: &[&str]) -> std::result::Result<Args, String> {
    parse_args(items.iter().map(|item| (*item).to_string()))
}

#[test]
fn parse_args_supports_config_and_check() {
    let parsed = args(&["--config", "config/codexs.toml", "--check"]).unwrap();
    assert_eq!(parsed.config, Some(PathBuf::from("config/codexs.toml")));
    assert!(parsed.check);
    assert!(!parsed.help);

    let parsed = args(&["--config=other.toml"]).unwrap();
    assert_eq!(parsed.config, Some(PathBuf::from("other.toml")));
    assert!(!parsed.check);

    assert!(args(&["--check"]).unwrap().check);
    assert!(args(&["--help"]).unwrap().help);
    assert!(args(&["--config"]).is_err());
    assert!(args(&["--config="]).is_err());
    assert!(args(&["--bogus"]).is_err());
}

#[test]
fn ensure_certificate_backs_up_before_reissuing_corrupt_leaf() {
    let dir = TempDir::new("cert-backup");
    let ca_cert = dir.path().join("ca.crt");
    let ca_key = dir.path().join("ca.key");
    ensure_local_ca(&ca_cert, &ca_key, 3650).unwrap();

    let leaf_cert = dir.path().join("leaf.crt");
    let leaf_key = dir.path().join("leaf.key");
    fs::write(&leaf_cert, b"old-cert-bytes").unwrap();
    fs::write(&leaf_key, b"old-key-bytes").unwrap();
    let san = vec!["chatgpt.com".to_string()];
    let spec = LeafSpec {
        ca_cert: &ca_cert,
        ca_key: &ca_key,
        leaf_cert: &leaf_cert,
        leaf_key: &leaf_key,
        common_name: "chatgpt.com",
        san: &san,
        validity_days: 3650,
        crl_url: None,
    };

    ensure_certificate("chatgpt", &spec).unwrap();
    let saved = backups(dir.path());
    assert_eq!(saved.len(), 2, "重签前应备份旧证书与私钥");
    let mut contents: Vec<Vec<u8>> = saved.iter().map(|path| fs::read(path).unwrap()).collect();
    contents.sort();
    let mut expected = vec![b"old-cert-bytes".to_vec(), b"old-key-bytes".to_vec()];
    expected.sort();
    assert_eq!(contents, expected, "备份内容应等于重签前文件");
    read_cert_info(&leaf_cert).expect("损坏叶子应被重签为可解析证书");

    ensure_certificate("chatgpt", &spec).unwrap();
    assert_eq!(backups(dir.path()).len(), 2, "证书有效时不应再备份或写入");
}
