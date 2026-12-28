#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Waiting,
    Playing,
    Finished,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Sit,
    Leave,
    Ready,
    Rematch,
}

#[derive(Clone, Copy)]
struct Seat {
    player: i64,
    vote: i64,
}

struct Lobby {
    id: i64,
    round: i64,
    phase: Phase,
    version: i64,
    seats: Vec<Seat>,
    votes: i64,
}

#[derive(Clone, Copy)]
struct Command {
    id: i64,
    version: i64,
    seat: i64,
    voted: bool,
    action: Action,
}

impl Lobby {
    fn open(id: i64, count: usize) -> Self {
        Self {
            id,
            round: 0,
            phase: Phase::Waiting,
            version: 1,
            seats: vec![Seat { player: 0, vote: 0 }; count],
            votes: 0,
        }
    }

    fn has_voted(&self, seat: i64) -> bool {
        self.seats
            .get(seat as usize)
            .is_some_and(|s| s.vote == self.version)
    }

    fn command(&self, seat: i64, action: Action) -> Command {
        Command {
            id: self.id,
            version: self.version,
            seat,
            voted: self.has_voted(seat),
            action,
        }
    }

    fn enter(&mut self, phase: Phase) {
        self.version += 1;
        self.phase = phase;
        self.votes = 0;
    }

    fn receive(&mut self, sender: i64, cmd: Command) -> bool {
        if sender <= 0 || cmd.id != self.id || cmd.version != self.version {
            return false;
        }
        let i = cmd.seat as usize;
        if self.phase == Phase::Playing || cmd.seat < 0 || i >= self.seats.len() {
            return false;
        }
        if cmd.voted != self.has_voted(cmd.seat) {
            return false;
        }
        let player = self.seats[i].player;
        if cmd.action == Action::Sit {
            if player != 0 || self.seats.iter().any(|s| s.player == sender) {
                return false;
            }
            self.seats[i].player = sender;
            self.enter(Phase::Waiting);
            return true;
        }
        if player != sender {
            return false;
        }
        if cmd.action == Action::Leave {
            self.seats[i].player = 0;
            self.enter(Phase::Waiting);
            return true;
        }
        if cmd.voted
            || (self.phase == Phase::Waiting && cmd.action != Action::Ready)
            || (self.phase == Phase::Finished && cmd.action != Action::Rematch)
        {
            return false;
        }
        self.seats[i].vote = self.version;
        self.votes += 1;
        if self.votes == self.seats.len() as i64 {
            self.round += 1;
            self.enter(Phase::Playing);
        }
        true
    }

    fn finish(&mut self, id: i64, round: i64) -> bool {
        if self.id != id || self.round != round || self.phase != Phase::Playing {
            return false;
        }
        self.enter(Phase::Finished);
        true
    }
}

pub fn lobby(seed: i64) -> i64 {
    let base = (seed & 65535) + 1;
    let mut room = Lobby::open(base, 8);
    let mut total = 0;
    for i in 0..8 {
        if room.receive(base + i, room.command(i, Action::Sit)) {
            total += 1;
        }
    }
    let mut late = room.command(0, Action::Rematch);
    let mut previous = base;
    for r in 0..32 {
        let first = (base + r * 3) & 7;
        if r > 0 && (r & 7) == 0 {
            let sender = room.seats[first as usize].player;
            if room.receive(sender, room.command(first, Action::Leave)) {
                total += 1;
            }
            if room.receive(base + r, room.command(first, Action::Sit)) {
                total += 1;
            }
        }
        if room.receive(previous, late) {
            total -= 1000;
        }
        let action = if (r & 7) == 0 {
            Action::Ready
        } else {
            Action::Rematch
        };
        late = room.command(first, action);
        previous = room.seats[first as usize].player;
        for i in 0..8 {
            let seat = (first + i) & 7;
            let sender = room.seats[seat as usize].player;
            if room.receive(sender, room.command(seat, action)) {
                total += sender * (room.votes + 1);
            }
        }
        if room.finish(base, r + 1) {
            total += room.round;
        }
    }
    total + room.version
}
