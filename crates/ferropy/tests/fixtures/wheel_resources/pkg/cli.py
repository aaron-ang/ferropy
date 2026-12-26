from pathlib import Path
import tinypkg

root = Path(__file__).parent
print((root / "words.txt").read_text().strip())
print((root / "unrecorded.txt").is_file())
print(tinypkg.banner())
