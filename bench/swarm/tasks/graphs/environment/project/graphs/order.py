class CircleError(ValueError):

    def __init__(self, circle):
        super().__init__('circle: ' + ' -> '.join(map(str, circle)))
        self.circle = circle


def order(needs):
    raise NotImplementedError


def stages(needs):
    raise NotImplementedError
