---
title: Explain a topic
description: Asks for a short explanation that suits the reader
arguments:
  - name: topic
    description: What to explain
    required: true
    suggestions: [MCP resources, MCP prompts, MCP tools]
  - name: reader
    description: Who the explanation is for
    required: true
    suggestions: [a new developer, an operator, a manager]
---
Explain {{topic}} to {{reader}}. Use at most five sentences, and end with one example.
