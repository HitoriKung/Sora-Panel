// A program that runs all the time, without visitors: a bot, a worker or a script that repeats.
// What it prints appears in the console of the panel. Settings come from the page Variables.
async function work() {
  console.log(new Date().toISOString(), "The program is running");
}

work();
setInterval(() => work().catch((e) => console.error(e)), 60_000);
