"use client";

import { useId, useState, useSyncExternalStore, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import formStyles from "@/components/ui/form.module.css";
import styles from "./ask.module.css";

type TextQuestion = {
  kind: "text";
  title: string;
  label: string;
  /** What is already there, selected so typing replaces it. */
  initial?: string;
  hint?: string;
  action: string;
  inputMode?: "text" | "decimal";
  /** An empty answer means something, rather than being unfinished. */
  allowEmpty?: boolean;
  answer: (value: string | null) => void;
};

type YesNoQuestion = {
  kind: "confirm";
  title: string;
  detail?: string;
  action: string;
  /** For what cannot be undone. */
  danger?: boolean;
  answer: (value: boolean) => void;
};

type Question = (TextQuestion | YesNoQuestion) & { id: number };

let current: Question | null = null;
let nextId = 0;
const listeners = new Set<() => void>();

function show(question: Question | null) {
  // A question replaced before it was answered was answered "no".
  if (current && question) dismiss(current);
  current = question;
  listeners.forEach((listener) => listener());
}

function dismiss(question: Question) {
  if (question.kind === "text") question.answer(null);
  else question.answer(false);
}

/**
 * Asks for a short text; resolves to null if the person backs out.
 *
 * Awaited like `window.prompt`, which it replaces: that box is the
 * browser's, looks like it, and can be switched off for good by a tick.
 */
export function askFor(question: Omit<TextQuestion, "kind" | "answer">): Promise<string | null> {
  return new Promise((answer) => show({ ...question, kind: "text", answer, id: nextId++ }));
}

/** Asks before doing something; resolves to whether to go ahead. */
export function confirmThat(question: Omit<YesNoQuestion, "kind" | "answer">): Promise<boolean> {
  return new Promise((answer) => show({ ...question, kind: "confirm", answer, id: nextId++ }));
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}

/** Where questions appear. Rendered once, by the signed-in layout. */
export function AskHost() {
  const question = useSyncExternalStore(
    subscribe,
    () => current,
    () => null,
  );
  if (!question) return null;

  function close() {
    if (current !== question || !question) return;
    current = null;
    dismiss(question);
    listeners.forEach((listener) => listener());
  }

  return question.kind === "text" ? (
    <AskText key={question.id} question={question} onClose={close} />
  ) : (
    <AskYesNo key={question.id} question={question} onClose={close} />
  );
}

function AskText({ question, onClose }: { question: TextQuestion; onClose: () => void }) {
  const inputId = useId();
  const hintId = useId();
  const [value, setValue] = useState(question.initial ?? "");
  const ready = question.allowEmpty === true || value.trim() !== "";

  function onSubmit(event: FormEvent) {
    event.preventDefault();
    if (!ready) return;
    show(null);
    question.answer(value.trim());
  }

  return (
    <Dialog title={question.title} onClose={onClose}>
      <form className={styles.form} onSubmit={onSubmit}>
        <div className={formStyles.field}>
          <label className={formStyles.label} htmlFor={inputId}>
            {question.label}
          </label>
          <input
            id={inputId}
            className={formStyles.input}
            value={value}
            inputMode={question.inputMode}
            aria-describedby={question.hint ? hintId : undefined}
            autoComplete="off"
            autoFocus
            onFocus={(event) => {
              // The name without its extension, which is the part people
              // rename; retyping ".jpg" is how files lose it.
              // A number's decimal point is not one.
              const dot = event.target.value.search(/\.[^.\s]*[a-z][^.\s]*$/i);
              event.target.setSelectionRange(0, dot > 0 ? dot : event.target.value.length);
            }}
            onChange={(event) => setValue(event.target.value)}
          />
          {question.hint ? (
            <span id={hintId} className={formStyles.hint}>
              {question.hint}
            </span>
          ) : null}
        </div>
        <div className={styles.actions}>
          <Button onClick={onClose}>Cancel</Button>
          <Button type="submit" variant="primary" disabled={!ready}>
            {question.action}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function AskYesNo({ question, onClose }: { question: YesNoQuestion; onClose: () => void }) {
  return (
    <Dialog title={question.title} onClose={onClose}>
      {question.detail ? <p className={styles.detail}>{question.detail}</p> : null}
      <div className={styles.actions}>
        <Button onClick={onClose}>Cancel</Button>
        <Button
          variant={question.danger ? "danger" : "primary"}
          onClick={() => {
            show(null);
            question.answer(true);
          }}
        >
          {question.action}
        </Button>
      </div>
    </Dialog>
  );
}
