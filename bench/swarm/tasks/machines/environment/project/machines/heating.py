class Heating:

    def __init__(self, plan, low=7.0, swing=0.5):
        raise NotImplementedError

    def wanted(self, weekday, minute):
        raise NotImplementedError

    def boost(self, degrees, now, seconds):
        raise NotImplementedError

    def away(self, until):
        raise NotImplementedError

    def update(self, now, weekday, minute, measured):
        raise NotImplementedError
