# The small repository every program is started in: 24 files of 80 lines, one commit.
set -eu
mkdir -p "$1/notes" && cd "$1"
printf '# Notes\n\nA small project to start in.\n' > README.md
for file in $(seq -w 1 24); do
  for line in $(seq -w 1 80); do
    echo "note $file line $line: the reader takes the next row and keeps its place"
  done > "notes/part-$file.txt"
done
git init -q -b main "$1"
git add README.md notes
git -c user.name=bench -c user.email=bench@example.com commit -q -m 'Start'
