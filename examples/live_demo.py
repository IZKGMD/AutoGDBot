"""Synthetic grounded observations to exercise the local live UI; not a GD client."""
import socket
import time

session = time.time_ns()
with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
    start = time.monotonic()
    for tick in range(0, 360, 4):
        x = tick * 312 / 240
        packet = f"AGD1,{session},{tick},{x:.5f},12,0,1"
        sock.sendto(packet.encode("ascii"), ("127.0.0.1", 39771))
        time.sleep(max(0, start + (tick + 4) / 240 - time.monotonic()))
