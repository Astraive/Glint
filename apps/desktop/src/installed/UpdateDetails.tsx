// Everything the user sees before a theme is updated or goes back (MGR-006):
// permissions, compatibility, the layout of every profile, both versions side by
// side, and the way back. Each new permission has a yes of its own.

import { Button } from "@ui-sdk/react/button";
import { Toggle } from "@ui-sdk/react/toggle";
import type { ThemeUpdate } from "../ipc.ts";
import { incompatibility } from "../states.ts";
import { addedPermissions, compatibilityChanges, surfaceText } from "./update.ts";
import { aboutPermission, nameWarning, platformWarning, reviewFacts, sourceNote } from "./words.ts";

export interface UpdateDetailsProps {
  update: ThemeUpdate;
  back: boolean;
  /** It is on offer from the registry that comes with Glint. */
  official: boolean;
  /** The new permissions the user said yes to. */
  allowed: readonly string[];
  onAllow?: (permission: string, yes: boolean) => void;
  /** Shows both versions; missing where only words can be. */
  onCompare?: (() => void) | undefined;
}

export function UpdateDetails({ update, back, official, allowed, onAllow, onCompare }: UpdateDetailsProps) {
  const { from, to, removed, kept, profiles } = update;
  const added = addedPermissions(update);
  const compatibility = compatibilityChanges(from, to);
  const warnings = [incompatibility(to), platformWarning(to), nameWarning(to, official)].filter((text) => text !== null);
  return (
    <>
      <p>{sourceNote(to, official)}</p>
      {warnings.map((text) => (
        <p className="review-warning" key={text}>
          {text}
        </p>
      ))}
      <h3>Permissions</h3>
      {added.length === 0 && <p>It asks for nothing new.</p>}
      {added.length > 0 && (
        <>
          <p>It asks for more than {from.version} did. Allow each one, or keep the version you have.</p>
          <ul className="permissions">
            {added.map((permission) => (
              <li key={permission.id}>
                <strong>{permission.reason}</strong>
                <span>New. {aboutPermission(permission)}.</span>
                <code>{permission.id}</code>
                <div className="section-actions">
                  <Toggle
                    className="button quiet"
                    aria-label={`Allow ${permission.id}`}
                    pressed={allowed.includes(permission.id)}
                    onPressedChange={(yes) => onAllow?.(permission.id, yes)}
                  >
                    Allow
                  </Toggle>
                </div>
              </li>
            ))}
          </ul>
        </>
      )}
      {kept.length > 0 && <p>Still allowed: {kept.join(", ")}.</p>}
      {removed.length > 0 && <p>Not asked for any more: {removed.join(", ")}.</p>}
      <h3>On this system</h3>
      {compatibility.length === 0 ? (
        <p>It works here as {from.version} does.</p>
      ) : (
        <ul className="profiles" aria-label="What works differently">
          {compatibility.map((text) => (
            <li key={text}>{text}</li>
          ))}
        </ul>
      )}
      <h3>Layout</h3>
      {profiles.length === 0 && <p>No profile uses it, so no surface changes.</p>}
      {profiles.map(({ id, active, surfaces }) => (
        <section key={id} aria-label={`Layout of ${id}`}>
          <p>
            In {id}
            {active ? ", the profile in use" : ""}:
          </p>
          <ul className="profiles">
            {surfaces.map((change) => (
              <li key={change.surface}>{surfaceText(change)}</li>
            ))}
          </ul>
        </section>
      ))}
      {onCompare && (
        <div className="section-actions">
          <Button className="button quiet" onClick={onCompare}>
            See both versions
          </Button>
        </div>
      )}
      <h3>If you change your mind</h3>
      <p>
        {back
          ? `${from.version} stays installed. Update again to return to it.`
          : `${from.version} stays installed. “Go back” on this page returns every profile to it, with what it was allowed.`}
      </p>
      <h3>The version you would get</h3>
      <dl className="rows review-facts">
        {reviewFacts(to).map((row) => (
          <div key={row.label}>
            <dt>{row.label}</dt>
            <dd>{row.value}</dd>
          </div>
        ))}
      </dl>
    </>
  );
}
