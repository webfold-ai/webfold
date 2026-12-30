use anyhow::{Result, ensure};
use std::{fs::File, io::{Read, Write}};
use webfold_cas::{MAX_ARCHIVE, masl, pack, unpack, verify};

fn bounded(path: &str) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)?.take((MAX_ARCHIVE+1) as u64).read_to_end(&mut data)?;
    ensure!(data.len() <= MAX_ARCHIVE, "input exceeds limit");
    Ok(data)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.as_slice() {
        [_, cmd, source, scope, input, output] if cmd == "pack" => {
            let a = pack(source, scope, &bounded(input)?).await?;
            // Never overwrite an existing artifact.
            let mut f = File::options().write(true).create_new(true).open(output)?;
            f.write_all(&a.bytes)?;
            f.sync_all()?;
            println!("root={} content={} bytes={}", a.root, a.content, a.bytes.len());
        }
        [_, cmd, source, scope, root, input] if cmd == "verify" => {
            let a = verify(source, scope, root, &bounded(input)?).await?;
            println!("verified root={} content={} bytes={}", a.root, a.content, a.bytes.len());
        }
        [_, cmd, source, scope, root, input, output] if cmd == "unpack" => {
            let a = bounded(input)?;
            let data = unpack(source, scope, root, &a).await?;
            let mut f = File::options().write(true).create_new(true).open(output)?;
            f.write_all(data)?;
            f.sync_all()?;
            println!("verified payload bytes={}", data.len());
        }
        [_, cmd, catalog_key, catalog, locator, root, out] if cmd == "masl-build" => {
            let (cid, data) = masl::build(catalog_key, &bounded(catalog)?, &bounded(locator)?, None)?;
            ensure!(cid.to_string()==*root,"authenticated root mismatch");
            let mut f=File::options().write(true).create_new(true).open(out)?;
            f.write_all(&data)?;
            f.sync_all()?;
            println!("verified MASL root={cid} bytes={}", data.len());
        }
        [_, cmd, scope, catalog_key, catalog, locator, root, inventory] if cmd == "masl-plan" => {
            let l=bounded(locator)?;
            let (cid, _) = masl::build(catalog_key, &bounded(catalog)?, &l, None)?;
            ensure!(cid.to_string()==*root,"authenticated root mismatch");
            let have: Vec<String>=serde_json::from_slice(&bounded(inventory)?)?;
            let missing=masl::missing(scope,&have,&l)?;
            println!("{}",serde_json::to_string_pretty(&missing)?);
        }
        _ => anyhow::bail!("usage: webfold-cas pack SOURCE_KEY SCOPE INPUT OUTPUT | verify SOURCE_KEY SCOPE EXPECTED_ROOT INPUT | unpack SOURCE_KEY SCOPE EXPECTED_ROOT INPUT OUTPUT | masl-build CATALOG_KEY CATALOG_JSON LOCATORS_JSON EXPECTED_ROOT OUT | masl-plan SCOPE CATALOG_KEY CATALOG_JSON LOCATORS_JSON EXPECTED_ROOT VERIFIED_INVENTORY_JSON"),
    }
    Ok(())
}
