use super::*;

type Point = (f64, f64);

fn vector(coord: ArenaCoord) -> Point {
    (f64::from(coord.x), f64::from(coord.y))
}

fn unit(coord: ArenaCoord) -> Option<Point> {
    let (x, y) = vector(coord);
    let length = x.hypot(y);
    (length.is_finite() && length > 0.0).then(|| (x / length, y / length))
}

fn cross(a: Point, b: Point) -> f64 {
    a.0 * b.1 - a.1 * b.0
}

fn predicted_conflict(
    own: &ArenaAiPlayer,
    heading: Point,
    opponent: &ArenaAiPlayer,
    horizon: f64,
) -> bool {
    let Some(direction) = unit(opponent.direction) else {
        return false;
    };
    let age = f64::from(own.snapshot_time) - f64::from(opponent.snapshot_time);
    if !(-0.05..=0.25).contains(&age) {
        return false;
    }
    let (ox, oy) = vector(opponent.position);
    let (x, y) = vector(own.position);
    let speed = f64::from(own.speed);
    let other_speed = f64::from(opponent.speed);
    let a = (heading.0 * speed, heading.1 * speed);
    let b = (direction.0 * other_speed, direction.1 * other_speed);
    let delta = (ox - x + b.0 * age, oy - y + b.1 * age);
    let divisor = cross(a, b);
    if divisor.abs() > 1e-6 {
        let arrival = cross(delta, b) / divisor;
        let trail = cross(delta, a) / divisor;
        if arrival > 0.0 && arrival <= horizon && trail >= 0.0 && trail <= arrival + 0.05 {
            return true;
        }
    }
    // Also check near head-on and parallel encounters.
    let relative = (a.0 - b.0, a.1 - b.1);
    let norm = relative.0 * relative.0 + relative.1 * relative.1;
    let time = if norm > 1e-6 {
        ((delta.0 * relative.0 + delta.1 * relative.1) / norm).clamp(0.0, horizon)
    } else {
        0.0
    };
    (delta.0 - relative.0 * time).hypot(delta.1 - relative.1 * time) < 1.0
}

fn plan(obs: &ArenaAiObservation, look: &ArenaAiLookahead) -> Result<i32, u32> {
    plan_scored(obs, look).map(|(turn, _)| turn)
}

pub(super) fn plan_scored(
    obs: &ArenaAiObservation,
    look: &ArenaAiLookahead,
) -> Result<(i32, f64), u32> {
    let nearby = validate(obs)?;
    if look.version != VERSION
        || look.size as usize != size_of::<ArenaAiLookahead>()
        || !look.horizon_seconds.is_finite()
        || !(0.05..=1.0).contains(&look.horizon_seconds)
        || look.headings.iter().any(|&heading| unit(heading).is_none())
        || look
            .exits
            .iter()
            .flatten()
            .any(|v| !v.is_finite() || *v < 0.0)
    {
        return Err(ERROR);
    }
    let speed = f64::from(obs.self_player.speed);
    if speed <= 0.0 {
        return Err(DECLINE);
    }

    let horizon = f64::from(look.horizon_seconds);
    let mut best: Option<(i32, f64)> = None;
    let mut runner_up = f64::NEG_INFINITY;
    for (index, turn) in [0, -1, 1].into_iter().enumerate() {
        let distance = f64::from(obs.sensors[index].distance);
        if !valid_turn(turn, obs.legal_turns) || distance < speed * 0.08 {
            continue;
        }
        let heading = unit(look.headings[index]).ok_or(ERROR)?;
        let exits = look.exits[index].map(|v| f64::from(v).min(speed));
        let options = exits.iter().filter(|&&d| d > speed * 0.18).count();
        let space = exits.iter().sum::<f64>() / (speed * 3.0);
        let safe_time = (distance / speed).min(1.0);
        let threat = nearby.iter().any(|other| {
            predicted_conflict(&obs.self_player, heading, other, horizon.min(safe_time))
        });
        let score = safe_time + space * 0.8 + options as f64 * 0.12
            - if threat { 2.0 } else { 0.0 }
            - if options == 0 { 0.4 } else { 0.0 }
            + if turn == 0 { 0.15 } else { 0.0 };
        if best.is_none_or(|(_, previous)| score > previous) {
            if let Some((_, previous)) = best {
                runner_up = runner_up.max(previous);
            }
            best = Some((turn, score));
        } else {
            runner_up = runner_up.max(score);
        }
    }
    best.map(|(turn, score)| {
        (
            turn,
            if runner_up.is_finite() {
                score - runner_up
            } else {
                -1.0
            },
        )
    })
    .ok_or(DECLINE)
}

/// Evaluate at most three moves, nine continuation probes and eight opponents.
///
/// # Safety
/// The same pointer contract as `arena_ai_decide` applies. Additionally,
/// a non-null aligned lookahead must be fully readable and not overlap output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arena_ai_plan(
    observation: *const ArenaAiObservation,
    lookahead: *const ArenaAiLookahead,
    output: *mut ArenaAiAction,
) -> u32 {
    if lookahead.is_null() || !lookahead.is_aligned() {
        return ERROR;
    }
    // SAFETY: The caller guarantees valid disjoint storage.
    unsafe { evaluate_ffi(observation, output, |obs| plan(obs, &*lookahead)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_options_and_predicted_trails_affect_choice() {
        let mut obs = super::super::tests::observation();
        obs.nearby_count = 0;
        obs.self_player.position = ArenaCoord { x: 0., y: 0. };
        for sensor in &mut obs.sensors {
            sensor.distance = 20.;
        }
        let mut look = ArenaAiLookahead {
            version: VERSION,
            size: 72,
            horizon_seconds: 0.5,
            headings: [
                ArenaCoord { x: 1., y: 0. },
                ArenaCoord { x: 0., y: 1. },
                ArenaCoord { x: 0., y: -1. },
            ],
            exits: [[20.; 3], [20.; 3], [0.; 3]],
        };
        assert_eq!(plan(&obs, &look), Ok(0));
        obs.nearby_count = 1;
        obs.nearby[0].position = ArenaCoord { x: 5., y: -2. };
        obs.nearby[0].direction = ArenaCoord { x: 0., y: 1. };
        obs.nearby[0].speed = 20.;
        assert_eq!(plan(&obs, &look), Ok(-1));
        look.exits[1][0] = f32::NAN;
        assert_eq!(plan(&obs, &look), Err(ERROR));
    }
}
