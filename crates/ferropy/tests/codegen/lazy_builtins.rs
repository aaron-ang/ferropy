use indoc::indoc;

use crate::differential;

#[test]
fn iter_takes_ranges_and_dict_views() {
    differential::compare(indoc! {"
        scores = {'a': 1, 'b': 2}
        for value in iter(range(3)):
            print(value)
        for key, value in iter(scores.items()):
            print(key, value)
        for key in iter(scores.keys()):
            print(key)
        print(list(iter(range(2, 9, 3))), list(iter(scores.values())))
        print(next(iter(range(5))), next(iter(scores.items()), None))
    "});
}
