# Compiles the shaders into res/. Only needed after changing res/cursor.hlsl.
f="/c/Program Files (x86)/Windows Kits/10/bin/10.0.26100.0/x64/fxc.exe"
for s in vs ps; do MSYS_NO_PATHCONV=1 "$f" /nologo /O3 /Qstrip_debug /Qstrip_reflect /T ${s}_4_0 /E $s /Fo res/cursor_$s.cso res/cursor.hlsl; done
