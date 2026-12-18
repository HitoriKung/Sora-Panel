"""A program that runs all the time, without visitors: a bot, a worker or a script that repeats.
What it prints appears in the console of the panel. Settings come from the page Variables."""
import time
from datetime import datetime


def work():
    print(datetime.now().isoformat(timespec="seconds"), "The program is running")


while True:
    work()
    time.sleep(60)
