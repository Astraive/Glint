import { show } from "../shared/page.tsx";
import { useTime } from "../shared/time.ts";
import "./clock.css";

function Clock() {
  const now = useTime();
  if (!now) return null;
  return (
    <main className="clock">
      <span className="ring" aria-hidden="true" />
      <h1>
        <time dateTime={now.iso}>{now.time}</time>
      </h1>
      <p>{now.date}</p>
    </main>
  );
}

show(<Clock />);
