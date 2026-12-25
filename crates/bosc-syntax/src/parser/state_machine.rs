use super::{Parser, ParserError};
use crate::ast::*;
use crate::token::{Span, TokenKind};

impl Parser {
    // ----------------------------------------------------
    // PARSE STATE MACHINE & EXTENSION
    // ----------------------------------------------------
    pub(super) fn parse_state_machine(&mut self) -> Result<StateMachineDef, ParserError> {
        let start_tok = self.expect(TokenKind::StateMachine)?;
        let (name, _) = self.expect_ident()?;
        let (target_table, status_field) = if self.peek_kind() == &TokenKind::For {
            self.advance();
            let (tbl, _) = self.expect_ident()?;
            let sf = if self.peek_kind() == &TokenKind::Dot {
                self.advance();
                self.expect_ident()?.0
            } else {
                "status".to_string()
            };
            (tbl, sf)
        } else {
            (name.clone(), "status".to_string())
        };
        self.expect(TokenKind::OpenBrace)?;

        let mut properties = Vec::new();
        let mut states = Vec::new();
        let mut transitions = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                match self.peek_kind().clone() {
                    TokenKind::State => {
                        states.push(self.parse_state()?);
                    }
                    TokenKind::Ident(s)
                        if s == "initial" && self.peek_second_kind() == Some(&TokenKind::State) =>
                    {
                        let init_span = self.advance().span;
                        let mut st = self.parse_state()?;
                        st.properties.push(Property {
                            name: "initial".to_string(),
                            value: Expr::BoolLit(true),
                            span: init_span,
                        });
                        states.push(st);
                    }
                    TokenKind::Transition => {
                        transitions.push(self.parse_transition()?);
                    }
                    TokenKind::Ident(s) if s == "states" => {
                        self.advance();
                        if self.peek_kind() == &TokenKind::Colon
                            || self.peek_kind() == &TokenKind::Assign
                        {
                            self.advance();
                            self.expect(TokenKind::OpenBracket)?;
                            while self.peek_kind() != &TokenKind::CloseBracket
                                && self.peek_kind() != &TokenKind::Eof
                            {
                                let st_span = self.peek().span;
                                let st_name = match self.peek_kind().clone() {
                                    TokenKind::StringLit(lit) => {
                                        self.advance();
                                        lit
                                    }
                                    _ => self.expect_ident()?.0,
                                };
                                states.push(StateDef {
                                    name: st_name,
                                    properties: Vec::new(),
                                    timeout: None,
                                    span: st_span,
                                });
                                if self.peek_kind() == &TokenKind::Comma {
                                    self.advance();
                                }
                            }
                            self.expect(TokenKind::CloseBracket)?;
                            if self.peek_kind() == &TokenKind::Semicolon {
                                self.advance();
                            }
                        } else {
                            self.expect(TokenKind::OpenBrace)?;
                            while self.peek_kind() != &TokenKind::CloseBrace
                                && self.peek_kind() != &TokenKind::Eof
                            {
                                let inner_start = self.cursor;
                                let parsed = self.parse_state();
                                if let Some(st) = self.recover_member(inner_start, parsed)? {
                                    states.push(st);
                                }
                            }
                            self.expect(TokenKind::CloseBrace)?;
                        }
                    }
                    TokenKind::Ident(_) => {
                        let (prop_name, prop_span) = self.expect_ident()?;
                        if self.peek_kind() == &TokenKind::Colon
                            || self.peek_kind() == &TokenKind::Assign
                        {
                            self.advance();
                            let value = self.parse_expr()?;
                            if self.peek_kind() == &TokenKind::Semicolon {
                                self.advance();
                            }
                            let normalized_name = if prop_name == "initial" {
                                "initialState".to_string()
                            } else {
                                prop_name
                            };
                            properties.push(Property {
                                name: normalized_name,
                                value,
                                span: prop_span,
                            });
                        } else {
                            return Err(ParserError::UnexpectedToken {
                                expected: "'=' or ':' after state machine property".to_string(),
                                found: self.peek_kind().clone(),
                                line: self.peek().span.line as usize,
                                col: self.peek().span.column as usize,
                            });
                        }
                    }
                    _ => {
                        return Err(ParserError::UnexpectedToken {
                            expected: "state, transition, or property".to_string(),
                            found: self.peek_kind().clone(),
                            line: self.peek().span.line as usize,
                            col: self.peek().span.column as usize,
                        });
                    }
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }

        let end_tok = self.expect(TokenKind::CloseBrace)?;
        Ok(StateMachineDef {
            name,
            annotations: Vec::new(),
            target_table,
            status_field,
            properties,
            states,
            transitions,
            span: Span::new(
                start_tok.span.start,
                end_tok.span.end,
                start_tok.span.line,
                start_tok.span.column,
            ),
        })
    }

    pub(super) fn parse_state_machine_ext(&mut self) -> Result<StateMachineExtDef, ParserError> {
        let start_tok = self.expect(TokenKind::StateMachineExtension)?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::Extends)?;
        let (target_sm, _) = self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;

        let mut states = Vec::new();
        let mut transitions = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                match self.peek_kind() {
                    TokenKind::State => states.push(self.parse_state()?),
                    TokenKind::Transition => transitions.push(self.parse_transition()?),
                    TokenKind::Ident(s) if s == "states" => {
                        self.advance();
                        if self.peek_kind() == &TokenKind::Colon
                            || self.peek_kind() == &TokenKind::Assign
                        {
                            self.advance();
                            self.expect(TokenKind::OpenBracket)?;
                            while self.peek_kind() != &TokenKind::CloseBracket
                                && self.peek_kind() != &TokenKind::Eof
                            {
                                let st_span = self.peek().span;
                                let st_name = match self.peek_kind().clone() {
                                    TokenKind::StringLit(lit) => {
                                        self.advance();
                                        lit
                                    }
                                    _ => self.expect_ident()?.0,
                                };
                                states.push(StateDef {
                                    name: st_name,
                                    properties: Vec::new(),
                                    timeout: None,
                                    span: st_span,
                                });
                                if self.peek_kind() == &TokenKind::Comma {
                                    self.advance();
                                }
                            }
                            self.expect(TokenKind::CloseBracket)?;
                            if self.peek_kind() == &TokenKind::Semicolon {
                                self.advance();
                            }
                        } else {
                            self.expect(TokenKind::OpenBrace)?;
                            while self.peek_kind() != &TokenKind::CloseBrace
                                && self.peek_kind() != &TokenKind::Eof
                            {
                                let inner_start = self.cursor;
                                let parsed = self.parse_state();
                                if let Some(st) = self.recover_member(inner_start, parsed)? {
                                    states.push(st);
                                }
                            }
                            self.expect(TokenKind::CloseBrace)?;
                        }
                    }
                    _ => {
                        return Err(ParserError::UnexpectedToken {
                            expected: "state or transition in state machine extension".to_string(),
                            found: self.peek_kind().clone(),
                            line: self.peek().span.line as usize,
                            col: self.peek().span.column as usize,
                        });
                    }
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }

        let end_tok = self.expect(TokenKind::CloseBrace)?;
        Ok(StateMachineExtDef {
            name,
            annotations: Vec::new(),
            target_state_machine: target_sm,
            states,
            transitions,
            span: Span::new(
                start_tok.span.start,
                end_tok.span.end,
                start_tok.span.line,
                start_tok.span.column,
            ),
        })
    }

    pub(super) fn parse_state(&mut self) -> Result<StateDef, ParserError> {
        let start_span = self.expect(TokenKind::State)?.span;
        let name = match self.peek_kind() {
            TokenKind::StringLit(s) => {
                let res = s.clone();
                self.advance();
                res
            }
            _ => self.expect_ident()?.0,
        };

        let mut properties = Vec::new();
        let mut timeout = None;

        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
            return Ok(StateDef {
                name,
                properties,
                timeout,
                span: start_span,
            });
        }

        self.expect(TokenKind::OpenBrace)?;

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            if self.peek_kind() == &TokenKind::Timeout {
                let to_span = self.advance().span;
                self.expect(TokenKind::OpenParen)?;
                let duration_expr = self.parse_expr()?;
                self.expect(TokenKind::CloseParen)?;
                self.expect(TokenKind::OpenBrace)?;

                let mut escalate_to = None;
                let mut action_name = None;

                while self.peek_kind() != &TokenKind::CloseBrace
                    && self.peek_kind() != &TokenKind::Eof
                {
                    if let TokenKind::EscalateTo = self.peek_kind() {
                        self.advance();
                        self.expect(TokenKind::Assign)?;
                        escalate_to = match self.advance().kind {
                            TokenKind::StringLit(s) => Some(s),
                            TokenKind::Ident(s) => Some(s),
                            _ => None,
                        };
                        if self.peek_kind() == &TokenKind::Comma
                            || self.peek_kind() == &TokenKind::Semicolon
                        {
                            self.advance();
                        }
                    } else if let TokenKind::Ident(s) = self.peek_kind().clone() {
                        if s == "action" {
                            self.advance();
                            self.expect(TokenKind::Assign)?;
                            action_name = match self.advance().kind {
                                TokenKind::Ident(act) => Some(act),
                                _ => None,
                            };
                            if self.peek_kind() == &TokenKind::Comma
                                || self.peek_kind() == &TokenKind::Semicolon
                            {
                                self.advance();
                            }
                        } else {
                            self.advance();
                        }
                    } else {
                        self.advance();
                    }
                }
                self.expect(TokenKind::CloseBrace)?;
                timeout = Some(TimeoutDef {
                    duration_expr,
                    escalate_to,
                    action_name,
                    span: to_span,
                });
            } else if let TokenKind::Ident(_) = self.peek_kind() {
                properties.push(self.parse_property()?);
            } else {
                self.advance();
            }
        }
        self.expect(TokenKind::CloseBrace)?;

        Ok(StateDef {
            name,
            properties,
            timeout,
            span: start_span,
        })
    }

    pub(super) fn parse_transition(&mut self) -> Result<TransitionDef, ParserError> {
        let start_span = self.expect(TokenKind::Transition)?.span;
        let (name, _) = self.expect_ident()?;

        let mut from_states = Vec::new();
        let mut to_state = String::new();
        let mut properties = Vec::new();
        let mut guard = None;
        let mut approval_matrix = None;
        let mut params = Vec::new();
        let mut on_transition = None;

        // Support concise header syntax: `transition submit from Draft to PendingApproval;`
        if self.peek_kind() == &TokenKind::From
            || matches!(self.peek_kind(), TokenKind::Ident(s) if s == "from")
        {
            self.advance();
            if self.peek_kind() == &TokenKind::OpenBracket {
                self.advance();
                while self.peek_kind() != &TokenKind::CloseBracket
                    && self.peek_kind() != &TokenKind::Eof
                {
                    let st = match self.peek_kind().clone() {
                        TokenKind::StringLit(s) => {
                            self.advance();
                            s
                        }
                        _ => self.expect_ident()?.0,
                    };
                    from_states.push(st);
                    if self.peek_kind() == &TokenKind::Comma {
                        self.advance();
                    }
                }
                self.expect(TokenKind::CloseBracket)?;
            } else {
                let st = match self.peek_kind().clone() {
                    TokenKind::StringLit(s) => {
                        self.advance();
                        s
                    }
                    _ => self.expect_ident()?.0,
                };
                from_states.push(st);
            }

            if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "to") {
                self.advance();
                to_state = match self.peek_kind().clone() {
                    TokenKind::StringLit(s) => {
                        self.advance();
                        s
                    }
                    _ => self.expect_ident()?.0,
                };
            }

            if self.peek_kind() == &TokenKind::Semicolon {
                self.advance();
                return Ok(TransitionDef {
                    name,
                    from_states,
                    to_state,
                    properties,
                    guard,
                    approval_matrix,
                    params,
                    on_transition,
                    span: start_span,
                });
            }
        }

        self.expect(TokenKind::OpenBrace)?;

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            match self.peek_kind() {
                TokenKind::Guard => {
                    self.advance();
                    if self.peek_kind() == &TokenKind::OpenParen {
                        self.advance();
                        let _p = self.expect_ident()?;
                        self.expect(TokenKind::CloseParen)?;
                    }
                    guard = Some(self.parse_block()?);
                }
                TokenKind::ApprovalMatrix => {
                    self.advance();
                    self.expect(TokenKind::OpenBrace)?;
                    let mut tiers = Vec::new();
                    while self.peek_kind() != &TokenKind::CloseBrace
                        && self.peek_kind() != &TokenKind::Eof
                    {
                        self.expect(TokenKind::Tier)?;
                        let (tier_name, tier_span) = self.expect_ident()?;
                        self.expect(TokenKind::OpenBrace)?;
                        let mut condition = Expr::BoolLit(true);
                        let mut roles = Vec::new();

                        while self.peek_kind() != &TokenKind::CloseBrace
                            && self.peek_kind() != &TokenKind::Eof
                        {
                            if let TokenKind::Ident(prop) = self.peek_kind().clone() {
                                if prop == "condition" {
                                    self.advance();
                                    self.expect(TokenKind::Assign)?;
                                    condition = self.parse_expr()?;
                                    if self.peek_kind() == &TokenKind::Comma
                                        || self.peek_kind() == &TokenKind::Semicolon
                                    {
                                        self.advance();
                                    }
                                } else if prop == "roles" {
                                    self.advance();
                                    self.expect(TokenKind::Assign)?;
                                    self.expect(TokenKind::OpenBracket)?;
                                    while self.peek_kind() != &TokenKind::CloseBracket
                                        && self.peek_kind() != &TokenKind::Eof
                                    {
                                        if let TokenKind::StringLit(r) = self.advance().kind {
                                            roles.push(r);
                                        }
                                        if self.peek_kind() == &TokenKind::Comma {
                                            self.advance();
                                        }
                                    }
                                    self.expect(TokenKind::CloseBracket)?;
                                    if self.peek_kind() == &TokenKind::Comma
                                        || self.peek_kind() == &TokenKind::Semicolon
                                    {
                                        self.advance();
                                    }
                                } else {
                                    self.advance();
                                }
                            } else {
                                self.advance();
                            }
                        }
                        self.expect(TokenKind::CloseBrace)?;
                        tiers.push(ApprovalTierDef {
                            name: tier_name,
                            condition,
                            roles,
                            span: tier_span,
                        });
                    }
                    self.expect(TokenKind::CloseBrace)?;
                    approval_matrix = Some(tiers);
                }
                TokenKind::Params => {
                    self.advance();
                    self.expect(TokenKind::OpenBrace)?;
                    while self.peek_kind() != &TokenKind::CloseBrace
                        && self.peek_kind() != &TokenKind::Eof
                    {
                        params.push(self.parse_field()?);
                    }
                    self.expect(TokenKind::CloseBrace)?;
                }
                TokenKind::From => {
                    self.advance();
                    if self.peek_kind() == &TokenKind::Colon {
                        self.advance();
                    } else {
                        self.expect(TokenKind::Assign)?;
                    }
                    if self.peek_kind() == &TokenKind::OpenBracket {
                        self.advance();
                        while self.peek_kind() != &TokenKind::CloseBracket
                            && self.peek_kind() != &TokenKind::Eof
                        {
                            let st = match self.advance().kind {
                                TokenKind::StringLit(s) => s,
                                TokenKind::Ident(s) => s,
                                _ => String::new(),
                            };
                            from_states.push(st);
                            if self.peek_kind() == &TokenKind::Comma {
                                self.advance();
                            }
                        }
                        self.expect(TokenKind::CloseBracket)?;
                    } else {
                        let st = match self.advance().kind {
                            TokenKind::StringLit(s) => s,
                            TokenKind::Ident(s) => s,
                            _ => String::new(),
                        };
                        from_states.push(st);
                    }
                    if self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                }
                TokenKind::Ident(s) if s == "from" => {
                    self.advance();
                    if self.peek_kind() == &TokenKind::Colon {
                        self.advance();
                    } else {
                        self.expect(TokenKind::Assign)?;
                    }
                    if self.peek_kind() == &TokenKind::OpenBracket {
                        self.advance();
                        while self.peek_kind() != &TokenKind::CloseBracket
                            && self.peek_kind() != &TokenKind::Eof
                        {
                            let st = match self.advance().kind {
                                TokenKind::StringLit(s) => s,
                                TokenKind::Ident(s) => s,
                                _ => String::new(),
                            };
                            from_states.push(st);
                            if self.peek_kind() == &TokenKind::Comma {
                                self.advance();
                            }
                        }
                        self.expect(TokenKind::CloseBracket)?;
                    } else {
                        let st = match self.advance().kind {
                            TokenKind::StringLit(s) => s,
                            TokenKind::Ident(s) => s,
                            _ => String::new(),
                        };
                        from_states.push(st);
                    }
                    if self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                }
                TokenKind::Ident(s) if s == "to" => {
                    self.advance();
                    if self.peek_kind() == &TokenKind::Colon {
                        self.advance();
                    } else {
                        self.expect(TokenKind::Assign)?;
                    }
                    to_state = match self.advance().kind {
                        TokenKind::StringLit(s) => s,
                        TokenKind::Ident(s) => s,
                        _ => String::new(),
                    };
                    if self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                }
                TokenKind::Ident(s) if s == "onTransition" || s == "effect" => {
                    self.advance();
                    if self.peek_kind() == &TokenKind::OpenParen {
                        self.advance();
                        while self.peek_kind() != &TokenKind::CloseParen
                            && self.peek_kind() != &TokenKind::Eof
                        {
                            self.advance();
                        }
                        self.expect(TokenKind::CloseParen)?;
                    }
                    on_transition = Some(self.parse_block()?);
                }
                TokenKind::Ident(_) => {
                    properties.push(self.parse_property()?);
                }
                _ => {
                    self.advance();
                }
            }
        }
        self.expect(TokenKind::CloseBrace)?;

        Ok(TransitionDef {
            name,
            from_states,
            to_state,
            properties,
            guard,
            approval_matrix,
            params,
            on_transition,
            span: start_span,
        })
    }
}
