module m;
  initial do k--; while (k > 0);
  initial begin
    do k--; while (k > 0);
    do
      some_long_function_name(argument_one, argument_two, argument_three, argument_four);
    while (k > 0);
    do begin
      k--;
    end while (k > 0);
  end
endmodule
