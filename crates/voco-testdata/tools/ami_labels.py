"""Print manifest segments for an AMI Mix-Headset clip from AMI's manual annotations.

Usage: python3 ami_labels.py ami_public_manual_1.6.2.zip MEETING

Speech is the union of every speaker's transcribed segments
(segments/MEETING.*.segments.xml, transcriber_start and transcriber_end);
overlap is where two or more speakers' segments cover the same time.
Times are rounded to whole milliseconds.
"""

import re
import sys
import zipfile


def speaker_segments(archive, meeting):
    pattern = re.compile(rb'transcriber_start="([\d.]+)" transcriber_end="([\d.]+)"')
    prefix = f"segments/{meeting}."
    for name in sorted(archive.namelist()):
        if name.startswith(prefix) and name.endswith(".segments.xml"):
            for start, end in pattern.findall(archive.read(name)):
                start_ms, end_ms = round(float(start) * 1000), round(float(end) * 1000)
                if start_ms < end_ms:
                    yield start_ms, end_ms


def covered(intervals, at_least):
    events = sorted([(s, 1) for s, _ in intervals] + [(e, -1) for _, e in intervals])
    depth, opened, out = 0, None, []
    for time, step in events:
        before = depth
        depth += step
        if before < at_least <= depth:
            opened = time
        elif depth < at_least <= before:
            if out and out[-1][1] == opened:
                out[-1] = (out[-1][0], time)
            elif opened < time:
                out.append((opened, time))
    return out


def main():
    archive = zipfile.ZipFile(sys.argv[1])
    meeting = sys.argv[2]
    intervals = list(speaker_segments(archive, meeting))
    labelled = [("speech", s, e) for s, e in covered(intervals, 1)]
    labelled += [("overlap", s, e) for s, e in covered(intervals, 2)]
    print("segment = [")
    for label, start, end in sorted(labelled, key=lambda x: (x[1], x[0])):
        print(f'    {{ label = "{label}", start_ms = {start}, end_ms = {end} }},')
    print("]")


main()
