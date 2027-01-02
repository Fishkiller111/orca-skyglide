"""Time a throwaway copy. Do not add telemetry, change waits or disable checks in production."""
import os
import shutil
import subprocess
import sys
from pathlib import Path

def replace(path, before, after):
    text=path.read_text()
    assert text.count(before)==1, (path,before)
    path.write_text(text.replace(before,after))

def measure(path, statement, key):
    replace(path,statement,'''let m4_start = std::time::Instant::now();
        ''' + statement + '''
        eprintln!("M4 '''+key+''' {}",m4_start.elapsed().as_micros());''')

def build(out,before=False,plain=False):
    src=Path("daemon")
    out.mkdir(parents=True)
    for name in ("native","src","examples"):
        shutil.copytree(src/name,out/name)
    for file in ("Cargo.toml","Cargo.lock","build.rs"):
        shutil.copyfile(src/file,out/file)
    for file in ("Cargo.toml","Cargo.lock"):
        p=out/file
        p.write_text(p.read_text().replace('name = "skyglide-daemon"', 'name = "skyglide-m4-sample"'))
    if before:
        undo=Path(__file__).resolve().with_name("journal.patch")
        subprocess.run(["patch","-R","-p2","-i",str(undo)],cwd=out,check=True)
    if not plain:
        instrument(out)
    (out/"examples/p0_fixture.rs").rename(out/"examples/m4_fixture.rs")
    target=Path(os.environ.get("CARGO_TARGET_DIR","daemon/target")).resolve()
    env=dict(os.environ,CARGO_TARGET_DIR=str(target),CARGO_INCREMENTAL="0",CARGO_BUILD_JOBS="4",
             CARGO_PROFILE_DEV_DEBUG="0",CARGO_PROFILE_TEST_DEBUG="0")
    subprocess.run(["cargo","build","--manifest-path",str(out/"Cargo.toml"),"--offline","--locked",
                    "--example","m4_fixture","--bin","skyglide-m4-sample"],env=env,check=True)
    for binary,name in (("examples/m4_fixture","fixture"),("skyglide-m4-sample","cli")):
        shutil.copy2(target/"debug"/binary,out/name)

def instrument(out):
    fixture=out/"examples/p0_fixture.rs"
    measure(fixture,"sleep(Duration::from_millis(95)).await;","injected")
    journal=out/"src/engine/journal.rs"
    measure(journal,'durable(journal.dir.join("issued"), b"v1")?;',"session_sync")
    replace(journal,'durable(path, record.to_string().as_bytes()).map_err(ioerr)?;', '''
            let m4_start=std::time::Instant::now();
            durable(path, record.to_string().as_bytes()).map_err(ioerr)?;
            eprintln!("M4 sync_{} {}",record["step"].as_str().unwrap_or("-"),m4_start.elapsed().as_micros());''')
    draft=out/"src/engine/draft.rs"
    replace(draft,'let result = match req.parse() {','''
        let m4_start=std::time::Instant::now();
        let parsed=req.parse();
        eprintln!("M4 parse {}",m4_start.elapsed().as_micros());
        let result = match parsed {''')
    measure(draft,"sleep(Duration::from_millis(delay)).await;","poll")
    replace(draft,"let raw = engine\n        .driver",'''let m4_start=std::time::Instant::now();
    let raw = engine
        .driver''')
    replace(draft,"    Ok(raw)\n}",'''    eprintln!("M4 ax {}",m4_start.elapsed().as_micros());
    Ok(raw)
}''')
    measure(draft,'let sel = bind(&engine, i.window).await?;', 'bind')
    measure(draft,'let _window = engine\n            .lanes\n            .acquire_window_lock(sel.pid.unwrap(), i.window)\n            .await;','queue')
    measure(draft,'let first = page::grid(&raw, &ocr)?;', 'grid')
    measure(draft,'let next = page::grid(&fresh, &[])?;', 'rebind')
    measure(draft,'let (count, refs) = page::comments(list, &i.author, &i.hint)?;', 'comments')
    measure(out/"src/cli.rs", 'f.sync_all().map_err(err)?;', 'cli_sync')

if __name__=="__main__":
    build(Path(sys.argv[1]).resolve(),"--before" in sys.argv,"--plain" in sys.argv)
