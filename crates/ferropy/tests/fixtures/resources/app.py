from pathlib import Path
import local_data


def echo(value: str) -> str:
    return value


root = Path(__file__).parent
print(echo((root / "words.txt").read_text().strip()))
print(local_data.read_data())
print((root / "../../project.toml").read_text().strip())
print((root / "assets/binary.dat").read_bytes().hex())
print(sorted(path.name for path in (root / "assets").iterdir()))
print(list((root / "assets/empty").iterdir()))
