# Builds once and shows only what needs attention. Usage: sh tools/build.sh [cargo arguments]
mkdir -p target; log=target/build-$1.log
case "$*" in *--release*) x= ;; *) x="--features dev" ;; esac
cargo ${@:-check} $x > $log 2>&1; r=$?
grep -E '^error' -A 9 $log | head -${LINES_MAX:-110}
[ $r = 0 ] && { grep -E '^test |^test result|panicked|^  (left|right)|^failures' -A 0 $log | grep -v '\.\.\. ok'; grep -cE '^warning' $log; }
[ $r != 0 ] && grep -E 'panicked|FAILED|  left|  right' -A 2 $log | head -40
exit $r
