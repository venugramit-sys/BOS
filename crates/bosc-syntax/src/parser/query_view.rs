use super::{Parser, ParserError};
use crate::ast::*;
use crate::token::{Span, TokenKind};

impl Parser {
    // ----------------------------------------------------
    // PARSE VIEW
    // ----------------------------------------------------
    pub(super) fn parse_view(&mut self) -> Result<ViewDef, ParserError> {
        let start_tok = self.expect(TokenKind::View)?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;

        let mut properties = Vec::new();
        let mut select_fields = Vec::new();
        let mut source_table = String::new();
        let mut joins = Vec::new();
        let mut where_filter = None;

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                match self.peek_kind().clone() {
                    TokenKind::Select => {
                        self.advance();
                        let has_brace = if self.peek_kind() == &TokenKind::OpenBrace {
                            self.advance();
                            true
                        } else {
                            false
                        };
                        while self.peek_kind() != &TokenKind::CloseBrace
                            && self.peek_kind() != &TokenKind::From
                            && self.peek_kind() != &TokenKind::Eof
                        {
                            if let TokenKind::Ident(ref kw) = self.peek_kind().clone() {
                                if kw.eq_ignore_ascii_case("from") {
                                    break;
                                }
                            }
                            let f_span = self.peek().span;
                            let field_expr = self.parse_expr()?;
                            let mut alias = None;
                            if let TokenKind::Ident(ref s) = self.peek_kind().clone() {
                                if s.eq_ignore_ascii_case("as") {
                                    self.advance();
                                    let (al, _) = self.expect_ident()?;
                                    alias = Some(al);
                                }
                            }
                            select_fields.push(ViewSelectField {
                                field_expr,
                                alias,
                                span: f_span,
                            });
                            if self.peek_kind() == &TokenKind::Comma {
                                self.advance();
                            }
                        }
                        if has_brace {
                            self.expect(TokenKind::CloseBrace)?;
                        }
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    }
                    TokenKind::From => {
                        self.advance();
                        let (tbl, _) = self.expect_ident()?;
                        source_table = tbl;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    }
                    TokenKind::Ident(ref kw) if kw.eq_ignore_ascii_case("select") => {
                        self.advance();
                        while self.peek_kind() != &TokenKind::CloseBrace
                            && self.peek_kind() != &TokenKind::From
                            && self.peek_kind() != &TokenKind::Eof
                        {
                            if let TokenKind::Ident(ref fkw) = self.peek_kind().clone() {
                                if fkw.eq_ignore_ascii_case("from") {
                                    break;
                                }
                            }
                            let f_span = self.peek().span;
                            let field_expr = self.parse_expr()?;
                            select_fields.push(ViewSelectField {
                                field_expr,
                                alias: None,
                                span: f_span,
                            });
                            if self.peek_kind() == &TokenKind::Comma {
                                self.advance();
                            }
                        }
                    }
                    TokenKind::Ident(ref kw) if kw.eq_ignore_ascii_case("from") => {
                        self.advance();
                        let (tbl, _) = self.expect_ident()?;
                        source_table = tbl;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    }
                    TokenKind::LeftJoin | TokenKind::InnerJoin => {
                        let is_left = *self.peek_kind() == TokenKind::LeftJoin;
                        let j_span = self.advance().span;
                        let (target_table, _) = self.expect_ident()?;
                        let mut alias = None;
                        if let TokenKind::Ident(ref s) = self.peek_kind().clone() {
                            if s.eq_ignore_ascii_case("as") {
                                self.advance();
                                let (al, _) = self.expect_ident()?;
                                alias = Some(al);
                            }
                        }
                        if self.peek_kind() == &TokenKind::For {
                            self.advance();
                        }
                        self.expect(TokenKind::OpenParen)?;
                        let condition = self.parse_expr()?;
                        self.expect(TokenKind::CloseParen)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                        joins.push(ViewJoinDef {
                            join_type: if is_left { JoinType::Left } else { JoinType::Inner },
                            target_table,
                            alias,
                            condition,
                            span: j_span,
                        });
                    }
                    TokenKind::Where => {
                        self.advance();
                        let has_brace = if self.peek_kind() == &TokenKind::OpenBrace {
                            self.advance();
                            true
                        } else {
                            false
                        };
                        where_filter = Some(self.parse_expr()?);
                        if has_brace {
                            self.expect(TokenKind::CloseBrace)?;
                        }
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    }
                    TokenKind::Ident(_) => {
                        if self.peek_second_kind() == Some(&TokenKind::Assign) {
                            properties.push(self.parse_property()?);
                        } else {
                            self.advance();
                        }
                    }
                    _ => {
                        self.advance();
                    }
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(ViewDef {
            name,
            annotations: Vec::new(),
            properties,
            select_fields,
            source_table,
            joins,
            where_filter,
            span: Span::new(
                start_tok.span.start,
                end_tok.span.end,
                start_tok.span.line,
                start_tok.span.column,
            ),
        })
    }

    // ----------------------------------------------------
    // PARSE QUERY
    // ----------------------------------------------------
    pub(super) fn parse_query(&mut self) -> Result<QueryDef, ParserError> {
        let start_tok = self.expect(TokenKind::Query)?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;

        let mut properties: Vec<Property> = Vec::new();
        let mut elements = Vec::new();
        let mut group_by = Vec::new();
        let mut having = None;
        let mut order_by = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                match self.peek_kind() {
                    TokenKind::Elements => {
                        self.advance();
                        self.expect(TokenKind::OpenBrace)?;
                        while self.peek_kind() != &TokenKind::CloseBrace
                            && self.peek_kind() != &TokenKind::Eof
                        {
                            if self.peek_kind() == &TokenKind::Dataitem {
                                let di_start = self.cursor;
                                let parsed = self.parse_dataitem();
                                if let Some(di) = self.recover_member(di_start, parsed)? {
                                    elements.push(di);
                                }
                            } else {
                                self.advance();
                            }
                        }
                        self.expect(TokenKind::CloseBrace)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    }
                    TokenKind::GroupBy => {
                        self.advance();
                        self.expect(TokenKind::OpenParen)?;
                        while self.peek_kind() != &TokenKind::CloseParen
                            && self.peek_kind() != &TokenKind::Eof
                        {
                            let (mut col, _) = self.expect_ident()?;
                            while self.peek_kind() == &TokenKind::Dot {
                                self.advance();
                                let (sub, _) = self.expect_ident()?;
                                col.push('.');
                                col.push_str(&sub);
                            }
                            group_by.push(col);
                            if self.peek_kind() == &TokenKind::Comma {
                                self.advance();
                            }
                        }
                        self.expect(TokenKind::CloseParen)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    }
                    TokenKind::Having => {
                        self.advance();
                        having = Some(self.parse_expr()?);
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    }
                    TokenKind::OrderBy => {
                        self.advance();
                        self.expect(TokenKind::OpenParen)?;
                        while self.peek_kind() != &TokenKind::CloseParen
                            && self.peek_kind() != &TokenKind::Eof
                        {
                            let (mut col, ord_span) = self.expect_ident()?;
                            while self.peek_kind() == &TokenKind::Dot {
                                self.advance();
                                let (sub, _) = self.expect_ident()?;
                                col.push('.');
                                col.push_str(&sub);
                            }
                            let mut ascending = true;
                            if let TokenKind::Ident(ref dir) = self.peek_kind().clone() {
                                if dir.eq_ignore_ascii_case("desc") {
                                    ascending = false;
                                    self.advance();
                                } else if dir.eq_ignore_ascii_case("asc") {
                                    ascending = true;
                                    self.advance();
                                }
                            }
                            order_by.push(QueryOrderByDef {
                                column: col,
                                ascending,
                                span: ord_span,
                            });
                            if self.peek_kind() == &TokenKind::Comma {
                                self.advance();
                            }
                        }
                        self.expect(TokenKind::CloseParen)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    }
                    TokenKind::Ident(s) if s == "columns" => {
                        let col_block_span = self.advance().span;
                        self.expect(TokenKind::OpenBrace)?;
                        let mut cols = Vec::new();
                        while self.peek_kind() != &TokenKind::CloseBrace
                            && self.peek_kind() != &TokenKind::Eof
                        {
                            if let TokenKind::Ident(ref c) = self.peek_kind().clone() {
                                if c == "column" {
                                    let c_span = self.advance().span;
                                    self.expect(TokenKind::OpenParen)?;
                                    let (col_name, _) = self.expect_ident()?;
                                    let src_field = if self.peek_kind() == &TokenKind::Comma
                                        || self.peek_kind() == &TokenKind::Semicolon
                                    {
                                        self.advance();
                                        self.expect_ident()?.0
                                    } else {
                                        col_name.clone()
                                    };
                                    self.expect(TokenKind::CloseParen)?;
                                    if self.peek_kind() == &TokenKind::OpenBrace {
                                        self.advance();
                                        self.expect(TokenKind::CloseBrace)?;
                                    }
                                    if self.peek_kind() == &TokenKind::Semicolon {
                                        self.advance();
                                    }
                                    cols.push(QueryColumnDef {
                                        name: col_name,
                                        source_field: src_field,
                                        aggregation: None,
                                        span: c_span,
                                    });
                                    continue;
                                }
                            }
                            self.advance();
                        }
                        self.expect(TokenKind::CloseBrace)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                        let src_tbl = properties
                            .iter()
                            .find(|p| p.name == "sourceTable" || p.name == "source_table")
                            .and_then(|p| match &p.value {
                                Expr::Ident(id) | Expr::StringLit(id) => Some(id.clone()),
                                _ => None,
                            })
                            .unwrap_or_else(|| name.clone());
                        elements.push(DataItemDef {
                            name: "root".to_string(),
                            table_name: src_tbl,
                            columns: cols,
                            filter: None,
                            join_type: None,
                            join_condition: None,
                            data_items: Vec::new(),
                            span: col_block_span,
                        });
                    }
                    TokenKind::Ident(_) => {
                        if self.peek_second_kind() == Some(&TokenKind::Assign)
                            || self.peek_second_kind() == Some(&TokenKind::Colon)
                        {
                            properties.push(self.parse_property()?);
                        } else {
                            self.advance();
                        }
                    }
                    _ => {
                        self.advance();
                    }
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(QueryDef {
            name,
            annotations: Vec::new(),
            properties,
            elements,
            group_by,
            having,
            order_by,
            span: Span::new(
                start_tok.span.start,
                end_tok.span.end,
                start_tok.span.line,
                start_tok.span.column,
            ),
        })
    }

    pub(super) fn parse_dataitem(&mut self) -> Result<DataItemDef, ParserError> {
        let start_tok = self.expect(TokenKind::Dataitem)?;
        self.expect(TokenKind::OpenParen)?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::Semicolon)?;
        let (table_name, _) = self.expect_ident()?;
        self.expect(TokenKind::CloseParen)?;
        self.expect(TokenKind::OpenBrace)?;

        let mut columns = Vec::new();
        let mut filter = None;
        let mut join_type = None;
        let mut join_condition = None;
        let mut child_dataitems = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                match self.peek_kind() {
                    TokenKind::Dataitem => {
                        child_dataitems.push(self.parse_dataitem()?);
                    }
                    TokenKind::LeftJoin | TokenKind::InnerJoin => {
                        let is_left = *self.peek_kind() == TokenKind::LeftJoin;
                        self.advance();
                        join_type = Some(if is_left { JoinType::Left } else { JoinType::Inner });
                        if self.peek_kind() == &TokenKind::OpenParen {
                            self.advance();
                            join_condition = Some(self.parse_expr()?);
                            self.expect(TokenKind::CloseParen)?;
                        }
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    }
                    TokenKind::Where => {
                        self.advance();
                        filter = Some(self.parse_expr()?);
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    }
                    TokenKind::Ident(s) => {
                        if s == "column" {
                            self.advance();
                            self.expect(TokenKind::OpenParen)?;
                            let (col_name, col_span) = self.expect_ident()?;
                            if self.peek_kind() == &TokenKind::Comma
                                || self.peek_kind() == &TokenKind::Semicolon
                            {
                                self.advance();
                            }
                            let (src_field, _) = self.expect_ident()?;
                            let mut aggregation = None;
                            if self.peek_kind() == &TokenKind::Semicolon {
                                self.advance();
                                let (agg_str, _) = self.expect_ident()?;
                                aggregation = match agg_str.to_lowercase().as_str() {
                                    "sum" => Some(AggregationFunc::Sum),
                                    "avg" | "average" => Some(AggregationFunc::Average),
                                    "count" => Some(AggregationFunc::Count),
                                    "min" => Some(AggregationFunc::Min),
                                    "max" => Some(AggregationFunc::Max),
                                    _ => None,
                                };
                            }
                            self.expect(TokenKind::CloseParen)?;
                            self.expect(TokenKind::OpenBrace)?;
                            self.expect(TokenKind::CloseBrace)?;
                            columns.push(QueryColumnDef {
                                name: col_name,
                                source_field: src_field,
                                aggregation,
                                span: col_span,
                            });
                        } else {
                            self.advance();
                        }
                    }
                    _ => {
                        self.advance();
                    }
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(DataItemDef {
            name,
            table_name,
            columns,
            filter,
            join_type,
            join_condition,
            data_items: child_dataitems,
            span: Span::new(
                start_tok.span.start,
                end_tok.span.end,
                start_tok.span.line,
                start_tok.span.column,
            ),
        })
    }
}
