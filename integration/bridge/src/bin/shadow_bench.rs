fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("usage: shadow_bench FILE [repeats]")?;
    let repeats = std::env::args()
        .nth(2)
        .map_or(Ok(100), |v| v.parse::<usize>())?;
    let (baseline, planner, count) =
        retrocycles_arena_bridge::benchmark_shadow_replay(std::path::Path::new(&path), repeats)?;
    println!(
        "evaluations={count} baseline_us={baseline:.3} planner_us={planner:.3} planner_per_input_us={:.3}",
        planner / count as f64
    );
    Ok(())
}
