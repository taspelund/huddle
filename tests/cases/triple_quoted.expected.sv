module m;
  localparam string S = """triple "quoted" string""";
  initial begin
    $display(
      """
    hello /* x */ there
        y
""",
      a
    );
    t = 1;
  end
endmodule
