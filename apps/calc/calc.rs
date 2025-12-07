//! UC - User Mode Calculator for RIX
//!
//! A simple calculator that runs in user mode (ring 3) using syscalls.
//! Supports +, -, *, /, %, and parentheses.

#![no_std]
#![no_main]

use core::ptr::addr_of;

#[path = "../userlib.rs"]
mod userlib;

use userlib::{exit, print, strlen};

// Token types for expression parser
#[derive(Clone, Copy, PartialEq)]
enum TokenType {
    Number,
    Plus,
    Minus,
    Multiply,
    Divide,
    Modulo,
    LParen,
    RParen,
    End,
    Error,
}

#[derive(Clone, Copy)]
struct Token {
    token_type: TokenType,
    value: i64,
}

// Parser state
struct Parser<'a> {
    pos: usize,
    expr: &'a [u8],
    current_token: Token,
}

impl<'a> Parser<'a> {
    fn new(expr: &'a [u8]) -> Self {
        let mut parser = Parser {
            pos: 0,
            expr,
            current_token: Token {
                token_type: TokenType::End,
                value: 0,
            },
        };
        parser.next_token();
        parser
    }

    fn skip_whitespace(&mut self) {
        while self.pos < self.expr.len()
            && (self.expr[self.pos] == b' ' || self.expr[self.pos] == b'\t')
        {
            self.pos += 1;
        }
    }

    fn next_token(&mut self) {
        self.skip_whitespace();

        if self.pos >= self.expr.len() || self.expr[self.pos] == 0 {
            self.current_token = Token {
                token_type: TokenType::End,
                value: 0,
            };
            return;
        }

        let c = self.expr[self.pos];
        match c {
            b'+' => {
                self.current_token = Token {
                    token_type: TokenType::Plus,
                    value: 0,
                };
                self.pos += 1;
            }
            b'-' => {
                self.current_token = Token {
                    token_type: TokenType::Minus,
                    value: 0,
                };
                self.pos += 1;
            }
            b'*' | b'x' | b'X' => {
                self.current_token = Token {
                    token_type: TokenType::Multiply,
                    value: 0,
                };
                self.pos += 1;
            }
            b'/' => {
                self.current_token = Token {
                    token_type: TokenType::Divide,
                    value: 0,
                };
                self.pos += 1;
            }
            b'%' => {
                self.current_token = Token {
                    token_type: TokenType::Modulo,
                    value: 0,
                };
                self.pos += 1;
            }
            b'(' => {
                self.current_token = Token {
                    token_type: TokenType::LParen,
                    value: 0,
                };
                self.pos += 1;
            }
            b')' => {
                self.current_token = Token {
                    token_type: TokenType::RParen,
                    value: 0,
                };
                self.pos += 1;
            }
            b'0'..=b'9' => {
                let mut value: i64 = 0;
                while self.pos < self.expr.len()
                    && self.expr[self.pos] >= b'0'
                    && self.expr[self.pos] <= b'9'
                {
                    value = value * 10 + (self.expr[self.pos] - b'0') as i64;
                    self.pos += 1;
                }
                self.current_token = Token {
                    token_type: TokenType::Number,
                    value,
                };
            }
            _ => {
                self.current_token = Token {
                    token_type: TokenType::Error,
                    value: 0,
                };
            }
        }
    }

    // Parse primary: number or parenthesized expression
    fn parse_primary(&mut self) -> i64 {
        match self.current_token.token_type {
            TokenType::Number => {
                let value = self.current_token.value;
                self.next_token();
                value
            }
            TokenType::LParen => {
                self.next_token(); // consume '('
                let value = self.parse_expression();
                if self.current_token.token_type != TokenType::RParen {
                    return 0; // Error: missing ')'
                }
                self.next_token(); // consume ')'
                value
            }
            TokenType::Minus => {
                self.next_token(); // consume '-'
                -self.parse_primary()
            }
            TokenType::Plus => {
                self.next_token(); // consume '+'
                self.parse_primary()
            }
            _ => 0,
        }
    }

    // Parse factor: handle *, /, %
    fn parse_factor(&mut self) -> i64 {
        let mut left = self.parse_primary();

        loop {
            let op = self.current_token.token_type;
            let is_implicit = op == TokenType::Number || op == TokenType::LParen;

            if op != TokenType::Multiply
                && op != TokenType::Divide
                && op != TokenType::Modulo
                && !is_implicit
            {
                break;
            }

            // Handle implicit multiplication
            let actual_op = if is_implicit {
                TokenType::Multiply
            } else {
                self.next_token();
                op
            };

            let right = self.parse_primary();

            match actual_op {
                TokenType::Multiply => left = left * right,
                TokenType::Divide => {
                    if right == 0 {
                        return 0; // Division by zero
                    }
                    left = left / right;
                }
                TokenType::Modulo => {
                    if right == 0 {
                        return 0; // Modulo by zero
                    }
                    left = left % right;
                }
                _ => {}
            }
        }

        left
    }

    // Parse term: handle +, -
    fn parse_term(&mut self) -> i64 {
        let mut left = self.parse_factor();

        while self.current_token.token_type == TokenType::Plus
            || self.current_token.token_type == TokenType::Minus
        {
            let op = self.current_token.token_type;
            self.next_token();
            let right = self.parse_factor();

            if op == TokenType::Plus {
                left = left + right;
            } else {
                left = left - right;
            }
        }

        left
    }

    // Parse full expression
    fn parse_expression(&mut self) -> i64 {
        self.parse_term()
    }
}

fn int_to_str(mut num: i64, buffer: &mut [u8; 32]) -> usize {
    let mut i = 0;
    let is_negative = num < 0;

    if num == 0 {
        buffer[0] = b'0';
        return 1;
    }

    if is_negative {
        num = -num;
    }

    let mut temp = [0u8; 32];
    let mut temp_i = 0;
    while num > 0 {
        temp[temp_i] = b'0' + (num % 10) as u8;
        temp_i += 1;
        num /= 10;
    }

    if is_negative {
        buffer[i] = b'-';
        i += 1;
    }

    while temp_i > 0 {
        temp_i -= 1;
        buffer[i] = temp[temp_i];
        i += 1;
    }

    i
}

#[no_mangle]
pub extern "C" fn _start(argc: i32, argv: *const *const u8, _api_ptr: usize) -> i32 {
    if argc < 2 {
        print("UC - User Mode Calculator\n");
        print("Usage: calc <expression>\n");
        print("Example: calc 10 + 5 * 3\n");
        print("         calc \"2(3 + 4)\"\n");
        print("Operators: +, -, *, x, /, %, ()\n");
        exit(1);
    }

    // Concatenate all arguments into a single expression buffer
    static mut EXPR_BUF: [u8; 256] = [0u8; 256];
    let mut pos = 0usize;
    
    unsafe {
        for i in 1..argc as usize {
            let arg_ptr = *argv.add(i);
            let arg_len = strlen(arg_ptr);
            
            // Copy argument to buffer
            for j in 0..arg_len {
                if pos < 255 {
                    EXPR_BUF[pos] = *arg_ptr.add(j);
                    pos += 1;
                }
            }
        }
        EXPR_BUF[pos] = 0; // Null terminate
    }

    // Create a slice from the expression
    let expr_slice = unsafe { core::slice::from_raw_parts(addr_of!(EXPR_BUF) as *const u8, pos + 1) };

    let mut parser = Parser::new(expr_slice);

    // Check for syntax errors before parsing
    if parser.current_token.token_type == TokenType::Error {
        print("Error: Invalid character in expression\n");
        exit(1);
    }

    if parser.current_token.token_type == TokenType::End {
        print("Error: Empty expression\n");
        exit(1);
    }

    // Parse and evaluate
    let result = parser.parse_expression();

    // Check if we consumed the entire expression
    if parser.current_token.token_type != TokenType::End {
        print("Error: Invalid expression syntax\n");
        exit(1);
    }

    // Format and display result
    print("Result = ");
    let mut result_str = [0u8; 32];
    let len = int_to_str(result, &mut result_str);

    // Print the number
    for i in 0..len {
        let s = [result_str[i]];
        print(unsafe { core::str::from_utf8_unchecked(&s) });
    }
    print("\n");

    exit(0);
}
