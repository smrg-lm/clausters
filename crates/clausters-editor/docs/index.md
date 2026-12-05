# clausters-editor

A Python editor with a **persistent interactive session**: the code you
evaluate stays alive in the session, and its output appears in the *post* window.
It also runs as a page in a browser tab, for JavaScript on the clausters
engine, and the page has a book of its own.

The keys, the documentation and the window are the editor's, the same in the
page: [The editor](editor.md).

## Try it

Each code block in the documentation has a copy button in its corner. Copy
this one, paste it in the editor and evaluate it with `Ctrl+Enter`:

```python
def greeting(name):
    return f"Hello, {name}"

greeting("world")
```

After evaluating it, `greeting` stays defined in the session: type
`greeting("again")` in the editor and press `Shift+Enter`.

With Session → Evaluate Contiguous Lines as a Block, `Ctrl+Enter` takes the
lines around the cursor that no blank line separates, as one block:

```python
a = 1
b = 2
print(a + b)
```

A file with **cells**, lines starting with `# %%`, is evaluated a cell at a
time:

```python
# %% Setup
x = 10

# %% Use it
x * 2
```

Hovering over a name already defined in the session (a variable, a function, a
method) shows its signature and its documentation; typing `(` or `,` inside a
call shows its parameters, with the current one highlighted. While typing, the
suggestions include what the session holds -- the names a `from module import *`
brought in, an object's attributes after its `.`, what a call returns
(`Server().boot(` shows `boot`'s parameters). All of it comes from
[Jedi](https://jedi.readthedocs.io/), which reads the file and the session together:
it is installed with the editor's package and in every environment the editor
creates; in another environment, `pip install jedi` turns it on.

`Ctrl+D` on a name no book documents shows the `pydoc` help taken from the
live session, so it also works with your own functions and imported modules.
`r.play` on a routine opens `Stream.play`, the method its class inherits, and
`r.clock` the attribute as its class declares it, not the value it holds now.

More: [how the session works](session.md)
