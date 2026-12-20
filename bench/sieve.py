def count_primes(limit):
    is_prime = [1] * limit
    is_prime[0] = 0
    is_prime[1] = 0
    p = 2
    while p * p < limit:
        if is_prime[p] == 1:
            m = p * p
            while m < limit:
                is_prime[m] = 0
                m += p
        p += 1
    count = 0
    for i in range(2, limit):
        if is_prime[i] == 1:
            count += 1
    return count

print(count_primes(1_000_000))
