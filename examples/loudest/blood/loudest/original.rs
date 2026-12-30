/// Finds the loudest window of a recording, for highlight marks.
/// Returns where the window with the largest sum of squares starts.
pub fn loudest(sound: &[i16], window: usize) -> u64 {
    if window == 0 || sound.len() < window {
        return 0;
    }
    let (mut sum, mut best, mut at) = (0u64, 0u64, 0u64);
    for i in 0..sound.len() {
        let v = sound[i] as i64;
        sum += (v * v) as u64;
        if i >= window {
            let old = sound[i - window] as i64;
            sum -= (old * old) as u64;
        }
        if i + 1 >= window && sum > best {
            best = sum;
            at = (i + 1 - window) as u64;
        }
    }
    at
}
