//! MASL scope bundles, typed locators, and non-destructive replication plans.
//! Source: https://dasl.ing/masl.html. Scope labels are not access control.
use anyhow::{Context, Result, ensure};
use dasl::cid::{Cid, Codec};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
pub struct Catalog {
    schema: String,
    scope: String,
    source_manifest: String,
    archive_count: usize,
    archives: Vec<Archive>,
}
#[derive(Deserialize)]
struct Archive {
    source_key: String, scope: String, source_bytes: usize,
    source_cid: String, root_cid: String, archive_key: String,
    archive_sha256: String, archive_bytes: usize, verified: bool,
}
#[derive(Deserialize)]
pub struct Locators {
    schema: String,
    scope: String,
    manifest_cid: String,
    manifest_key: String,
    locators: Vec<Locator>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Locator {
    path: String, cid: String, car_cid: String, archive_key: String,
    offset: usize, length: usize, source_key: String, root_cid: String,
}

#[derive(Serialize)]
struct DataMeta<'a> {
    source_key: &'a str, source_manifest: &'a str, scope: &'a str,
    car: Cid, car_root: Cid, bytes: usize, car_offset: usize,
}
#[derive(Serialize)]
struct CarMeta<'a> { archive_key: &'a str, bytes: usize, root: Cid }
#[derive(Serialize)]
#[serde(untagged)]
enum Metadata<'a> {
    Data(DataMeta<'a>),
    Car(CarMeta<'a>),
}
#[derive(Serialize)]
struct Resource<'a> {
    src: Cid,
    #[serde(rename="content-type")]
    content_type: &'static str,
    #[serde(rename="webfold-v1")]
    meta: Metadata<'a>,
}
#[derive(Serialize)]
struct BundleMeta<'a> {
    scope: &'a str, source_catalog: &'a str, source_manifest: &'a str,
    access: &'static str, artifact_count: usize,
}
#[derive(Serialize)]
struct Bundle<'a> {
    name: String,
    resources: BTreeMap<String, Resource<'a>>,
    #[serde(rename="webfold-v1")]
    meta: BundleMeta<'a>,
    #[serde(skip_serializing_if="Option::is_none")]
    prev: Option<Cid>,
}

fn strict_cid(s: &str, codec: Codec) -> Result<Cid> {
    // A SHA-256 CIDv1 in lowercase base32 has 59 characters.
    ensure!(s.len()==59 && s.starts_with('b') && s.bytes().all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b)), "invalid CID syntax");
    let c: Cid = s.parse()?;
    let b=c.as_bytes();
    ensure!(b.len()==36 && b[..4]==[1, codec as u8, 0x12, 32] && c.to_string()==s, "wrong CID profile");
    Ok(c)
}
fn safe_key(s: &str) -> bool {
    !s.is_empty() && s.len()<=1024 && !s.contains('\\') && !s.chars().any(char::is_control)
        && s.split('/').all(|p| !p.is_empty() && p!="." && p!="..")
}
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

/// Reconstruct the exact MASL document from a catalog and its locator receipt.
/// The expected CID comes from an independently authenticated release.
pub fn build(catalog_key: &str, catalog_bytes: &[u8], locator_bytes: &[u8], previous: Option<&str>) -> Result<(Cid, Vec<u8>)> {
    ensure!(catalog_bytes.len()<=crate::MAX_ARCHIVE && locator_bytes.len()<=crate::MAX_ARCHIVE, "metadata too large");
    ensure!(safe_key(catalog_key), "invalid catalog key");
    let sha=hex(Cid::digest_sha2(Codec::Raw,catalog_bytes).hash());
    ensure!(catalog_key.ends_with(&format!("catalog-{sha}.json")), "catalog checksum mismatch");
    let c: Catalog=serde_json::from_slice(catalog_bytes)?;
    let l: Locators=serde_json::from_slice(locator_bytes)?;
    ensure!(c.schema=="webfold.car-catalog.v1" && l.schema=="webfold.masl-locators.v1" && c.scope==l.scope && safe_key(&c.scope) && safe_key(&c.source_manifest), "catalog/locator scope mismatch");
    ensure!(c.archive_count==c.archives.len() && c.archives.len()==l.locators.len() && c.archive_count<=10_000, "archive count mismatch");
    let mut by_key=BTreeMap::new();
    for row in &l.locators { ensure!(by_key.insert(row.source_key.as_str(),row).is_none(), "duplicate locator"); }
    let mut resources=BTreeMap::new();
    for a in &c.archives {
        ensure!(a.verified && a.scope==c.scope && safe_key(&a.source_key) && safe_key(&a.archive_key), "invalid archive receipt");
        let r=by_key.remove(a.source_key.as_str()).context("missing locator")?;
        let payload=strict_cid(&a.source_cid,Codec::Raw)?;
        let root=strict_cid(&a.root_cid,Codec::Drisl)?;
        let car=strict_cid(&r.car_cid,Codec::Raw)?;
        ensure!(hex(car.hash())==a.archive_sha256 && a.archive_key.ends_with(&format!("{}.car",a.archive_sha256)), "archive digest mismatch");
        ensure!(r.cid==a.source_cid && r.root_cid==a.root_cid && r.archive_key==a.archive_key && r.length==a.source_bytes && r.offset>=36 && r.offset.checked_add(r.length)==Some(a.archive_bytes) && a.archive_bytes<=crate::MAX_ARCHIVE, "invalid byte range");
        let name=a.source_key.rsplit('/').next().context("missing name")?;
        ensure!(name.ends_with(".gz") && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)), "unsupported resource filename");
        let path=format!("/data/{name}");
        ensure!(r.path==path,"locator path mismatch");
        ensure!(resources.insert(path,Resource{src:payload, content_type:"application/gzip",meta:Metadata::Data(DataMeta{source_key:&a.source_key,source_manifest:&c.source_manifest,scope:&c.scope,car,car_root:root,bytes:a.source_bytes,car_offset:r.offset})}).is_none(),"duplicate resource");
        ensure!(resources.insert(format!("/archives/{name}.car"),Resource{src:car,content_type:"application/vnd.ipld.car",meta:Metadata::Car(CarMeta{archive_key:&a.archive_key,bytes:a.archive_bytes,root})}).is_none(),"duplicate archive");
    }
    ensure!(by_key.is_empty(),"unreferenced locators");
    let prev=previous.map(|s|strict_cid(s,Codec::Drisl)).transpose()?;
    let b=Bundle{name:format!("Webfold {} evidence",c.scope),resources,meta:BundleMeta{scope:&c.scope,source_catalog:catalog_key,source_manifest:&c.source_manifest,access:"private; labels are not ACLs",artifact_count:c.archive_count},prev};
    let data=dasl::drisl::to_vec(&b)?;
    ensure!(data.len()<=crate::MAX_ARCHIVE,"MASL size exceeds limit");
    let actual=Cid::digest_sha2(Codec::Drisl,&data);
    if previous.is_none() {
        ensure!(actual.to_string()==l.manifest_cid && l.manifest_key.ends_with(&format!("{actual}.cbor")),"MASL root mismatch");
    }
    Ok((actual,data))
}

/// Plan missing archives against a *verified* receiver inventory; never delete
/// missing old entries or copy across scopes. Receiver still verifies the bytes.
pub fn missing(scope: &str, receiver_verified: &[String], target: &[u8]) -> Result<Vec<Locator>> {
    ensure!(target.len()<=crate::MAX_ARCHIVE,"target exceeds limit");
    let l: Locators=serde_json::from_slice(target)?;
    ensure!(l.schema=="webfold.masl-locators.v1" && l.scope==scope && safe_key(scope),"scope mismatch");
    let have=receiver_verified.iter().map(|s|strict_cid(s,Codec::Raw).map(|c|c.to_string())).collect::<Result<BTreeSet<_>>>()?;
    let mut seen=BTreeSet::new();
    let mut missing=Vec::new();
    for row in l.locators {
        let cid=strict_cid(&row.car_cid,Codec::Raw)?;
        ensure!(safe_key(&row.archive_key) && row.archive_key.ends_with(&format!("{}.car",hex(cid.hash()))) && row.offset.checked_add(row.length).is_some_and(|n|n<=crate::MAX_ARCHIVE),"invalid locator");
        if !have.contains(&row.car_cid) && seen.insert(row.car_cid.clone()) {missing.push(row);}
    }
    Ok(missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cid_profile() {
        let c=Cid::digest_sha2(Codec::Raw,b"foo");
        assert_eq!(strict_cid(&c.to_string(),Codec::Raw).unwrap(),c);
        assert!(strict_cid(&c.to_string(),Codec::Drisl).is_err());
        assert!(strict_cid("baf",Codec::Raw).is_err());
    }
    #[test]
    fn paths() {
        assert!(safe_key("scope/dataset.gz"));
        assert!(!safe_key("scope/../dataset.gz"));
        assert!(!safe_key("/scope"));
    }

    #[test]
    fn independent_masl_fixture_and_delta() {
        let catalog = br#"{"schema":"webfold.car-catalog.v1","scope":"test","source_manifest":"source/manifest.json","archive_count":1,"archives":[{"source_key":"source/item.gz","scope":"test","source_bytes":3,"source_cid":"bafkreibme22gw2h7y2h7tg2fhqotaqjucnbc24deqo72b6mkl2egezxhvy","root_cid":"bafyreihnckcpc2naw5skd3anfs3sgdqyoewm5yd3otcr2azibb72ahmnau","archive_key":"cas/test/149a82b040e17cf7e21927fe265f4f24a05587c0401a446f0f5dc98becc39db1.car","archive_sha256":"149a82b040e17cf7e21927fe265f4f24a05587c0401a446f0f5dc98becc39db1","archive_bytes":264,"verified":true}]}"#;
        let locators = br#"{"schema":"webfold.masl-locators.v1","scope":"test","manifest_cid":"bafyreibq46tst25phnkq3zml6piah3cffmm2rv5f5h4jyxa7bfkznyqjnq","manifest_key":"cas/test/bafyreibq46tst25phnkq3zml6piah3cffmm2rv5f5h4jyxa7bfkznyqjnq.cbor","locators":[{"path":"/data/item.gz","cid":"bafkreibme22gw2h7y2h7tg2fhqotaqjucnbc24deqo72b6mkl2egezxhvy","car_cid":"bafkreiautkblaqhbpt36egjh7ytf6tzeubkypqcadjcg6d25zgf6zq45we","archive_key":"cas/test/149a82b040e17cf7e21927fe265f4f24a05587c0401a446f0f5dc98becc39db1.car","offset":261,"length":3,"source_key":"source/item.gz","root_cid":"bafyreihnckcpc2naw5skd3anfs3sgdqyoewm5yd3otcr2azibb72ahmnau"}]}"#;
        let (root, body) = build("cas/test/catalog-b9a013e38f5da6ea50fb4a050b508cf937b96b4a3560b1278d13ef8172ee934c.json", catalog, locators, None).unwrap();
        assert_eq!(root.to_string(), "bafyreibq46tst25phnkq3zml6piah3cffmm2rv5f5h4jyxa7bfkznyqjnq");
        assert_eq!(body.len(), 812);
        assert_eq!(missing("test", &[], locators).unwrap().len(), 1);
        assert!(missing("test", &["bafkreiautkblaqhbpt36egjh7ytf6tzeubkypqcadjcg6d25zgf6zq45we".to_owned()], locators).unwrap().is_empty());
        assert!(missing("other", &[], locators).is_err());
    }
}
