def collatz_len(start):
    n = start
    steps = 0
    while n > 1:
        if n % 2 == 0:
            n //= 2
        else:
            n = 3 * n + 1
        steps += 1
    return steps

total = 0
for i in range(1, 200_001):
    total += collatz_len(i)
print(total)
