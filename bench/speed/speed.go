package main

import (
	"fmt"
	"math"
	"time"
)

func fib(n int64) int64 {
	if n < 2 {
		return n
	}
	return fib(n-1) + fib(n-2)
}

func collatz(limit int64) int64 {
	var best int64
	for i := int64(1); i < limit; i++ {
		n, steps := i, int64(0)
		for n != 1 {
			if n%2 == 0 {
				n = n / 2
			} else {
				n = 3*n + 1
			}
			steps++
		}
		if steps > best {
			best = steps
		}
	}
	return best
}

type Mode int

const (
	Patrol Mode = iota
	Chase
	Attack
)

type Enemy struct {
	x, y float64
	mode Mode
	wait int64
	hits int64
}
type Player struct{ x, y float64 }
type Level struct {
	tick    int64
	enemies []Enemy
	players []Player
}

func level(count int64) Level {
	var l Level
	for i := int64(0); i < count; i++ {
		l.enemies = append(l.enemies, Enemy{x: float64(i*7919%1000) * 0.1})
	}
	for i := 0; i < 4; i++ {
		l.players = append(l.players, Player{x: float64(i)*25 + 10})
	}
	return l
}

func (l *Level) step(seconds float64) {
	speed := 2.0
	for i := range l.enemies {
		e := &l.enemies[i]
		e.mode = Patrol
		dx := -speed
		if (l.tick+int64(i))%120 < 60 {
			dx = speed
		}
		for _, p := range l.players {
			gap := p.x - e.x
			if math.Abs(gap) < 1 {
				e.mode = Attack
				dx = 0
				if e.wait == 0 {
					e.hits++
					e.wait = 30
				}
				break
			}
			if math.Abs(gap) < 6 {
				e.mode = Chase
				if gap < 0 {
					dx = -speed
				} else {
					dx = speed
				}
			}
		}
		if e.wait > 0 {
			e.wait--
		}
		e.x += dx * seconds
	}
	l.tick++
}

func main() {
	a := time.Now()
	fmt.Println(fib(40))
	fmt.Println(time.Since(a).Milliseconds())
	b := time.Now()
	fmt.Println(collatz(3_000_000))
	fmt.Println(time.Since(b).Milliseconds())
	c := time.Now()
	l := level(1000)
	for i := 0; i < 20000; i++ {
		l.step(1.0 / 60)
	}
	hits := int64(0)
	for _, e := range l.enemies {
		hits += e.hits
	}
	fmt.Println(hits)
	fmt.Println(time.Since(c).Milliseconds())
}
