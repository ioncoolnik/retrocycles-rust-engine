fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("usage: shadow_replay FILE")?;
    let (count, checksum) =
        retrocycles_arena_bridge::verify_shadow_replay(std::path::Path::new(&path))?;
    println!("records={count} decision_checksum={checksum:016x}");
    Ok(())
}
