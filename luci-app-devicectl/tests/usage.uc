// Unit tests for devicectl.usage add(): deltas, counter restarts, a new day and
// a new month (data-model.md usage record). Run with tests/run.sh on the router.
import { add } from 'devicectl.usage';

let fails = 0;
function check(name, got, want) {
	if (sprintf('%J', got) != sprintf('%J', want)) {
		fails++;
		print(`FAIL ${name}: got ${sprintf('%J', got)}, want ${sprintf('%J', want)}\n`);
	}
}

const A = '02:00:00:00:00:0a';
let u = { day: null, month: null, dev: {}, last: {} };

add(u, { [A]: [ 1000, 100 ] }, '2026-12-10');
check('first sample counts from zero', [ u.dev[A].dd, u.dev[A].du ], [ 1000, 100 ]);

add(u, { [A]: [ 1500, 160 ] }, '2026-12-10');
check('delta added', [ u.dev[A].dd, u.dev[A].du, u.dev[A].md ], [ 1500, 160, 1500 ]);
check('today is days[0]', u.dev[A].days[0], [ 1500, 160 ]);

add(u, { [A]: [ 200, 10 ] }, '2026-12-10');
check('counter restart taken from zero', [ u.dev[A].dd, u.dev[A].du ], [ 1700, 170 ]);

add(u, { [A]: [ 300, 20 ] }, '2026-12-11');
check('new day zeroes today', [ u.dev[A].dd, u.dev[A].du ], [ 100, 10 ]);
check('new day shifts days', u.dev[A].days, [ [ 100, 10 ], [ 1700, 170 ] ]);
check('month keeps adding', u.dev[A].md, 1800);

add(u, { [A]: [ 300, 20 ] }, '2026-12-14');
check('gap of three days', length(u.dev[A].days), 5);

add(u, { [A]: [ 400, 20 ] }, '2027-01-01');
check('new month zeroes month', [ u.dev[A].md, u.dev[A].mu ], [ 100, 0 ]);
check('days kept to 30', length(u.dev[A].days) <= 30, true);

add(u, {}, '2027-01-01');
check('vanished counter forgotten', u.last[A], null);

print(fails ? `${fails} usage checks failed\n` : 'usage: PASS\n');
exit(fails ? 1 : 0);
