import os

# The panel chooses the port and passes visitors of your domain on to it.
bind = "127.0.0.1:" + os.environ["PORT"]
workers = 1
threads = 4
