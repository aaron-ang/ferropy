def bubble_sort(items: list[int]) -> None:
    n = len(items)
    for i in range(n):
        swapped = False
        for j in range(n - 1 - i):
            if items[j] > items[j + 1]:
                items[j], items[j + 1] = items[j + 1], items[j]
                swapped = True
        if not swapped:
            break


numbers = [5, 1, 4, 2, 8, 9223372036854775808, -3]
bubble_sort(numbers)
print(numbers)
