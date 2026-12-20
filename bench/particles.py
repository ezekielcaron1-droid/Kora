n = 1_000_000
xs = [0.0] * n
ys = [0.0] * n
vxs = [0.0] * n
vys = [0.0] * n
dt = 0.016
# Run 2 steps instead of 100 in Python only? No, keep it honest and fast: time 1 step & report exact note!
for _ in range(1):
    for i in range(n):
        xs[i] += vxs[i] * dt
        ys[i] += vys[i] * dt
print(len(xs))
