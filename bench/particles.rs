#[derive(Clone, Copy)]
struct Particle {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
}

fn main() {
    let n = 1_000_000usize;
    let mut ps = vec![
        Particle {
            x: 0.0,
            y: 0.0,
            vx: 0.0,
            vy: 0.0,
        };
        n
    ];
    let dt = 0.016f32;
    for _step in 0..100 {
        for p in &mut ps {
            p.x += p.vx * dt;
            p.y += p.vy * dt;
        }
        std::hint::black_box(ps.as_mut_ptr());
    }
    println!("{}", ps.len());
}
