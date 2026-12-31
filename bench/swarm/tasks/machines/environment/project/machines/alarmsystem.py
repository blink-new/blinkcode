class AlarmSystem:

    def __init__(self, code, sensors, exit_time=30, entry_time=20):
        raise NotImplementedError

    def at(self, now):
        raise NotImplementedError

    def arm(self, now, code, stay=False):
        raise NotImplementedError

    def disarm(self, now, code):
        raise NotImplementedError

    def trigger(self, now, sensor):
        raise NotImplementedError

    def close(self, now, door):
        raise NotImplementedError
