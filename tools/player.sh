# Opens foreign, broken and picture files in the player on the hidden test desktop: sh tools/player.sh folder
S="$1"; mkdir -p "$S" shots
make() { ffmpeg -v error -y -f lavfi -i testsrc2=s=1280x720:r=30:d=6 -f lavfi -i sine=440:d=6 "$@"; }
make -c:v libx264 -preset ultrafast -c:a aac "$S/fremd ü.mkv" & make -c:v libvpx -deadline realtime -b:v 2M -c:a libvorbis "$S/web.webm" &
ffmpeg -v error -y -f lavfi -i testsrc2=s=1600x900 -frames:v 1 "$S/bild.png" & wait
head -c 200000 "$S/fremd ü.mkv" > "$S/broken.mkv"; head -c 5000 /dev/urandom > "$S/junk.mp4"
i=0; for f in "fremd ü.mkv" web.webm bild.png broken.mkv junk.mp4; do i=$((i+1)); python tools/window.py "open:$S/$f" wait:1.6 shot:shots/p$i.png mem close; done
python tools/window.py "open:$S/fremd ü.mkv" wait:1 key:0x46 wait:.6 shot:shots/p6.png key:0x1B wait:.4 shot:shots/p7.png close
