class Elevator:

    def __init__(self, floors, start=0):
        raise NotImplementedError

    def call(self, floor, way):
        raise NotImplementedError

    def go(self, floor):
        raise NotImplementedError

    def step(self):
        raise NotImplementedError
