fn isqrt(n: i64) -> i64 {
    if n <= 0 { return 0; }
    if n < 4 { return 1; }
    let mut x = n;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

fn lcg(s: i64) -> i64 {
    let mut x = (s.wrapping_mul(1103515245).wrapping_add(12345)) % 2147483647;
    if x < 0 { x = -x; }
    x
}

fn abs_i64(x: i64) -> i64 {
    if x < 0 { -x } else { x }
}

fn clamp_i64(x: i64, lo: i64, hi: i64) -> i64 {
    if x < lo { return lo; }
    if x > hi { return hi; }
    x
}

fn sin_deg_1000(deg: i64) -> i64 {
    let d = clamp_i64(deg, 0, 90);
    let num = 4 * d * (180 - d);
    let den = 40500 - d * (180 - d);
    if den == 0 { return 0; }
    (num * 1000) / den
}

fn cos_deg_1000(deg: i64) -> i64 {
    sin_deg_1000(90 - clamp_i64(deg, 0, 90))
}

#[allow(clippy::too_many_arguments)]
fn run_sim(
    n_earth: usize,
    n_theia: usize,
    steps: i64,
    stride: i64,
    gamma_pm: i64,
    angle_deg: i64,
    v_ratio_pm: i64,
    core_frac_pm: i64,
    k_eos_silicate: i64,
    k_eos_iron: i64,
    mode_bench: i64,
) {
    let n = n_earth + n_theia;
    let mut px = vec![0i64; n];
    let mut py = vec![0i64; n];
    let mut vx = vec![0i64; n];
    let mut vy = vec![0i64; n];
    let mut ax = vec![0i64; n];
    let mut ay = vec![0i64; n];
    let mut mass = vec![0i64; n];
    let mut mat = vec![0i64; n];
    let mut temp = vec![0i64; n];

    let r_earth = 950i64;
    let r_theia = clamp_i64(isqrt(gamma_pm * 1000) * 950 / 1000, 380, 900);
    let r_roche = 2900i64;
    let eps = 165i64;
    let eps2 = eps * eps;
    let g_force = 680i64;

    let mut seed = 421973i64;
    let earth_x0 = -1050i64;
    let earth_y0 = 0i64;
    let core_r_earth = (r_earth * isqrt(core_frac_pm * 1000)) / 1000;
    let golden_angle = 2399i64;
    let mut idx = 0usize;
    for i in 0..n_earth {
        let ii = i as i64;
        let ne = n_earth as i64;
        let rad_num = ((ii * 2 + 1) * 1000000) / (ne * 2);
        let rad = (r_earth * isqrt(rad_num)) / 1000;
        let ang_idx = (ii * golden_angle) % 3600;
        let quad = ang_idx / 900;
        let sub_deg = (ang_idx % 900) / 10;
        let s_raw = sin_deg_1000(sub_deg);
        let c_raw = cos_deg_1000(sub_deg);
        let (sx, sy) = match quad {
            1 => (-s_raw, c_raw),
            2 => (-c_raw, -s_raw),
            3 => (s_raw, -c_raw),
            _ => (c_raw, s_raw),
        };
        seed = lcg(seed);
        let jitter = (seed % 21) - 10;
        px[idx] = earth_x0 + (rad * sx) / 1000 + jitter;
        py[idx] = earth_y0 + (rad * sy) / 1000 - jitter;
        if rad <= core_r_earth {
            mat[idx] = 1;
            mass[idx] = 24;
            temp[idx] = 4800;
        } else {
            mat[idx] = 0;
            mass[idx] = 10;
            temp[idx] = 1800;
        }
        idx += 1;
    }

    let r_contact = r_earth + r_theia;
    let sep = r_contact + 1050;
    let sin_b = sin_deg_1000(angle_deg);
    let cos_b = cos_deg_1000(angle_deg);
    let b_offset = (r_contact * sin_b) / 1000;
    let theia_x0 = earth_x0 + sep;
    let theia_y0 = earth_y0 + b_offset;
    let core_r_theia = (r_theia * isqrt(core_frac_pm * 1000)) / 1000;

    let v_esc = 2150i64;
    let v_imp = (v_esc * v_ratio_pm) / 1000;
    let vx_init = -(v_imp * cos_b) / 1000;
    let vy_init = -(v_imp * sin_b) / 3500;

    for j in 0..n_theia {
        let jj = j as i64;
        let nt = n_theia as i64;
        let rad_num = ((jj * 2 + 1) * 1000000) / (nt * 2);
        let rad = (r_theia * isqrt(rad_num)) / 1000;
        let ang_idx = (jj * golden_angle + 450) % 3600;
        let quad = ang_idx / 900;
        let sub_deg = (ang_idx % 900) / 10;
        let s_raw = sin_deg_1000(sub_deg);
        let c_raw = cos_deg_1000(sub_deg);
        let (sx, sy) = match quad {
            1 => (-s_raw, c_raw),
            2 => (-c_raw, -s_raw),
            3 => (s_raw, -c_raw),
            _ => (c_raw, s_raw),
        };
        seed = lcg(seed);
        let jitter = (seed % 17) - 8;
        px[idx] = theia_x0 + (rad * sx) / 1000 + jitter;
        py[idx] = theia_y0 + (rad * sy) / 1000 - jitter;
        if rad <= core_r_theia {
            mat[idx] = 3;
            mass[idx] = 24;
            temp[idx] = 4200;
        } else {
            mat[idx] = 2;
            mass[idx] = 10;
            temp[idx] = 1600;
        }
        vx[idx] = vx_init;
        vy[idx] = vy_init;
        idx += 1;
    }

    let mut m_tot = 0i64;
    let mut cm_x = 0i64;
    let mut cm_y = 0i64;
    let mut cm_vx = 0i64;
    let mut cm_vy = 0i64;
    for i in 0..n {
        let mi = mass[i];
        m_tot += mi;
        cm_x += mi * px[i];
        cm_y += mi * py[i];
        cm_vx += mi * vx[i];
        cm_vy += mi * vy[i];
    }
    cm_x /= m_tot;
    cm_y /= m_tot;
    cm_vx /= m_tot;
    cm_vy /= m_tot;
    for i in 0..n {
        px[i] -= cm_x;
        py[i] -= cm_y;
        vx[i] -= cm_vx;
        vy[i] -= cm_vy;
    }

    use std::io::{self, Write};
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    if mode_bench == 0 {
        let _ = writeln!(
            out,
            "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            n, steps, stride, r_earth, r_roche, gamma_pm, angle_deg, v_ratio_pm
        );
        for i in 0..n {
            let _ = writeln!(out, "{}\n{}", mat[i], mass[i]);
        }
    }

    let mut frame = 0i64;
    let mut last_hash = 17i64;
    for step in 0..steps {
        ax.fill(0);
        ay.fill(0);
        let mut ep = 0i64;
        for i in 0..n {
            let xi = px[i];
            let yi = py[i];
            let vxi = vx[i];
            let vyi = vy[i];
            let mi = mass[i];
            let mati = mat[i];
            let is_core_i = mati == 1 || mati == 3;
            for j in (i + 1)..n {
                let dx = px[j] - xi;
                let dy = py[j] - yi;
                let d2 = dx * dx + dy * dy;
                let r2 = d2 + eps2;
                let r = isqrt(r2);
                if r > 0 {
                    let mj = mass[j];
                    ep -= (g_force * mi * mj) / (r + 10);
                    let fg = (g_force * 100) / r2;
                    let mut fx = (fg * dx) / r;
                    let mut fy = (fg * dy) / r;

                    let matj = mat[j];
                    let is_core_j = matj == 1 || matj == 3;
                    let h_cut = 235i64;
                    if r < h_cut {
                        let overlap = h_cut - r;
                        let k_eos = if is_core_i && is_core_j { k_eos_iron } else { k_eos_silicate };
                        let fp = (k_eos * overlap) / (r + 45);
                        fx -= (fp * dx) / r;
                        fy -= (fp * dy) / r;

                        let dvx = vx[j] - vxi;
                        let dvy = vy[j] - vyi;
                        let vr = dx * dvx + dy * dvy;
                        if vr < 0 {
                            let damp = clamp_i64((-vr) / (r * 36 + 1), 0, 85);
                            fx -= (damp * dx) / r;
                            fy -= (damp * dy) / r;
                            let dt_heat = clamp_i64(damp * 2, 0, 480);
                            if temp[i] + dt_heat < 18000 { temp[i] += dt_heat; }
                            if temp[j] + dt_heat < 18000 { temp[j] += dt_heat; }
                        }
                    }
                    ax[i] += fx * mj;
                    ay[i] += fy * mj;
                    ax[j] -= fx * mi;
                    ay[j] -= fy * mi;
                }
            }
        }

        let mut ek = 0i64;
        let mut lz = 0i64;
        let mut tmax = 0i64;
        let mut m_disk = 0i64;
        let mut core_disk = 0i64;
        for i in 0..n {
            vx[i] = clamp_i64(vx[i] + ax[i] / 100, -8000, 8000);
            vy[i] = clamp_i64(vy[i] + ay[i] / 100, -8000, 8000);
            px[i] += vx[i] / 25;
            py[i] += vy[i] / 25;
            let mi = mass[i];
            let v2 = (vx[i] * vx[i] + vy[i] * vy[i]) / 1000;
            ek += (mi * v2) / 2;
            lz += mi * (px[i] * vy[i] - py[i] * vx[i]) / 1000;
            if temp[i] > tmax { tmax = temp[i]; }
            let dist = isqrt(px[i] * px[i] + py[i] * py[i]);
            if dist > 1450 && dist < 6800 {
                m_disk += mi;
                if mat[i] == 1 || mat[i] == 3 { core_disk += mi; }
            }
        }

        if mode_bench == 0 && (step % stride == 0 || step == steps - 1) {
            let _ = writeln!(
                out,
                "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
                frame, step, ek, ep, lz, tmax, m_disk, core_disk
            );
            for i in 0..n {
                let _ = writeln!(
                    out,
                    "{}\n{}\n{}\n{}\n{}",
                    px[i], py[i], vx[i], vy[i], temp[i]
                );
            }
            frame += 1;
        }
        last_hash = (last_hash * 31 + abs_i64(ek + ep + lz + tmax + m_disk + core_disk)) % 1000000007;
    }

    if mode_bench != 0 {
        let _ = writeln!(out, "{}", last_hash);
    }
    let _ = out.flush();
}

fn main() {
    // __PARAMS_START__
    let n_earth = 132usize;
    let n_theia = 48usize;
    let steps = 110i64;
    let stride = 2i64;
    let gamma_pm = 140i64;
    let angle_deg = 45i64;
    let v_ratio_pm = 1020i64;
    let core_frac_pm = 325i64;
    let k_eos_silicate = 26i64;
    let k_eos_iron = 46i64;
    let mode_bench = 0i64;
    // __PARAMS_END__
    run_sim(n_earth, n_theia, steps, stride, gamma_pm, angle_deg, v_ratio_pm, core_frac_pm, k_eos_silicate, k_eos_iron, mode_bench);
}
