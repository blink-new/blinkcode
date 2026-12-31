class Washer:

    def __init__(self, programs):
        raise NotImplementedError

    def start(self, name, now, delay=0):
        raise NotImplementedError

    def pause(self, now):
        raise NotImplementedError

    def resume(self, now):
        raise NotImplementedError

    def stop(self, now):
        raise NotImplementedError

    def door(self, now):
        raise NotImplementedError

    def status(self, now):
        raise NotImplementedError
