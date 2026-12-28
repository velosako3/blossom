# SPDX-License-Identifier: AGPL-3.0-or-later
"""Adds up a umdh snapshot by who allocated: the module, and the innermost named frames outside the allocator."""
import collections, re, sys

SKIP = re.compile(r"ntdll|kernelbase|kernel32|ucrtbase|msvcrt|RtlpAlloc|HeapAlloc|malloc|operator new|alloc::|raw_vec|__rust|_realloc|_calloc", re.I)
head = re.compile(r"^([0-9A-Fa-f]+) bytes .*?(?:in ([0-9A-Fa-f]+) allocations \(@ ([0-9A-Fa-f]+) \+|\+ ([0-9A-Fa-f]+) at)")
modules, places = collections.Counter(), collections.Counter()
size, stack = 0, []
def close():
    global size, stack
    if size:
        good = [f for f in stack if not SKIP.search(f)] or stack or ["?"]
        modules[good[0].split("!")[0].lower()] += size
        places[" < ".join(re.sub(r"\+[0-9A-Fa-f]+$", "", f)[:70] for f in good[:5])] += size
    size, stack = 0, []
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    found = re.match(r"^\s*([0-9A-Fa-f]+) bytes", line)
    if found:
        close()
        many = re.search(r"in ([0-9A-Fa-f]+) allocations \(@ ([0-9A-Fa-f]+)", line)
        size = int(many[1], 16) * int(many[2], 16) if many else int(found[1], 16)
    elif line.startswith(("\t", " ")) and line.strip():
        stack.append(line.strip().split(" (")[0])
    elif not line.strip():
        close()
close()
print(f"{sum(modules.values()) / 2**20:.1f} MB", *(f"{m} {n / 2**20:.2f}" for m, n in modules.most_common(16)), sep=" | ")
for place, n in places.most_common(int(sys.argv[2])):
    print(f"{n / 2**20:7.2f}  {place}")
