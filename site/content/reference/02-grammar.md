---
title: Grammar
summary: The syntax of Cute in EBNF, as the parser reads it.
---

This grammar follows the parser in `crates/cutec/src/parser.rs`. It says what
parses. What the parser accepts may still be refused by a later check: a
`signal` in a `struct`, for one, or a `for` over a `String`.

## Notation

`x?` is optional, `x*` is zero or more, `x+` is one or more, `|` separates
alternatives and text in quotes is a token. `NL` is a line end or `;`, under
the rules of [Lexical structure](../reference/01-lexical-structure.md).
`list(x, close)` stands for `( x ( "," x )* ","? )? close`: a comma list that
allows a trailing comma.

## Files and declarations

```text
file        = NL* ( ( import | declaration ) NL* )*
import      = "import" dotted
dotted      = NAME ( "." MEMBER )*

declaration = attribute* modifier* ( const | function | struct | class
            | object | interface | enum | test )
attribute   = "@" MEMBER ( "(" list(attrArg, ")") )?
attrArg     = ( MEMBER ":" )? ( NAME | STRING | INT )
modifier    = "extern" | "private" | "async" | "override" | "slot"

const       = "let" NAME ":" type "=" expr
function    = "fn" MEMBER typeParams? "(" list(param, ")") ( "->" type )? block?
typeParams  = "<" list(typeParam, ">")
typeParam   = NAME ( ":" constraint ( "+" constraint )* )?
constraint  = NAME ( "." NAME )?
param       = attribute* MEMBER ":" type ( "=" expr )?

struct      = "struct" NAME classParams? bases? "{" member* "}"
class       = "class" NAME classParams? bases? "{" member* "}"
object      = "object" NAME classParams? bases? "{" member* "}"
classParams = "<" list(NAME, ">")
bases       = ":" dotted ( "," dotted )*
interface   = "interface" NAME "{" requirement* "}"
requirement = "async"? function
            | "signal" MEMBER "(" list(param, ")")
            | "prop" MEMBER ":" type
enum        = "enum" dotted "{" ( case ( ( "," | NL ) case )* )? "}"
case        = MEMBER ( "(" list(caseField, ")") )?
caseField   = ( MEMBER ":" )? type

test        = "test" STRING block
            | "test" "async"? function
            | ( "setup" | "cleanup" ) block
```

`MEMBER` is any word, `NAME` is a word that is not reserved. A function without
a body is valid only in bindings and interfaces.

## Members

```text
member   = attribute* modifier* ( function | init | deinit | signal
         | handler | tree | field ) ( NL | "," )
init     = "init" "(" list(param, ")") block?
deinit   = "deinit" block
signal   = "signal" MEMBER "(" list(param, ")")
tree     = "tree" node
field    = ( "owned" | "child" | "weak" )? ( "prop" | "var" | "let" )?
           MEMBER ":" type ( "=" expr )?
handler  = "on" ( "self" "." )? path ( "(" list(NAME, ")") )?
           ( "in" postfix )? block
path     = MEMBER ( ( "(" list(argument, ")") )? "!"? "." MEMBER )*
node     = "{" ( ( MEMBER ":" expr | handler
              | dotted ( "as" NAME )? node ) NL )* "}"
```

The keyword of a field (`var`, `let`, `prop`) may be left out only in a
`struct`. Fields of a `struct` may be separated by commas.

## Types

```text
type     = ( "owned" | "child" | "weak" )? ( fnType | baseType "?"? )
baseType = "(" type ")"
         | "[" type "]"
         | "[" type ":" type "]"
         | dotted ( "<" list(type, ">") )?
fnType   = "async"? "fn" "(" list(type, ")") ( "->" type )?
```

A type takes at most one `?`. A `?` after the result of a function type belongs
to the result, so a nullable function is written `(fn())?`.

## Statements

```text
block     = "{" NL* ( statement NL* )* "}"
statement = ( "let" | "var" ) NAME ( ":" type )? "=" expr
          | "return" expr?
          | "break"
          | "continue"
          | "for" NAME "in" expr block
          | "while" expr block
          | "while" "let" NAME "=" binary block
          | handler
          | "assert" expr ( "," expr )?
          | "assert" "stops" "(" expr ")" block
          | expr ( ( "=" | "+=" | "-=" | "*=" | "/=" ) expr )?
```

## Expressions

The levels of `binary` are listed in
[Operators](../reference/03-operators.md).

```text
expr     = binary ( "else" block )?
binary   = unary ( binaryOp unary )*
unary    = ( "await" | "background" | "-" | "!" ) unary | postfix
postfix  = primary suffix*
suffix   = ( "." | "?." ) MEMBER typeArgs?
         | "(" list(argument, ")")
         | "[" expr "]"
         | "?" | "!"
         | "as" "?" type
argument = ( MEMBER ":" )? expr
primary  = INT | FLOAT | STRING | "true" | "false" | "null" | "self"
         | "super" "." MEMBER
         | NAME typeArgs?
         | "(" expr ")"
         | "[" "]" | "[" ":" "]"
         | "[" list(expr, "]")
         | "[" list(expr ":" expr, "]")
         | closure | if | match | block
closure  = ( "||" | "|" list(NAME ( ":" type )?, "|") ) statement
if       = "if" ( "let" NAME "=" )? binary block
           ( "else" ( if | block ) )?
match    = "match" binary "{" ( arm ( "," | NL ) )* "}"
arm      = pattern "=>" statement
pattern  = "_" | "null" | "true" | "false" | "-"? ( INT | FLOAT ) | STRING
         | dotted ( "(" list(pattern, ")") )?
typeArgs = "<" list(type, ">")
```

`typeArgs` is read as type arguments only when `(` follows the closing `>`.
Before the name of a function, `<` must also touch the name, so `a < b` stays a
comparison. `as?` ends a chain of suffixes: write `(x as? Editor)?.path`.

## Limits of the parser

Expressions, blocks, types and patterns may nest 200 deep. A chain such as
`a + b + ...` or `a.b().c()...` may have 2000 links.
