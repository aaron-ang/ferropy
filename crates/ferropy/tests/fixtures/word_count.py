def word_count(text: str) -> dict[str, int]:
    counts: dict[str, int] = {}
    for word in text.split():
        counts[word] = counts.get(word, 0) + 1
    return counts


counts = word_count("the quick brown fox jumps over the lazy dog the end")
for word, count in counts.items():
    print(word, count)
print(counts)
print(len(counts))
